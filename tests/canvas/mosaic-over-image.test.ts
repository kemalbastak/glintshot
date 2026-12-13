import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { addShape, applyCrop, AssetStore, emptyDoc, intersect } from '../../src/annotation';
import type { AnnotationDoc, Box, ShapeDraft } from '../../src/annotation';
import { composeBase } from '../../src/annotation/base-layer';
import { copyRows } from '../../src/annotation/mosaic';
import { frameBitmap, noiseFrame, pixel, samePixels } from '../setup/canvas';
import { editing, editorExport, part, place, wholeOf } from '../setup/export';
import { MODES } from '../setup/redaction';
import { boxOf, draft, measure, noMods } from '../setup/shapes';

const frame = noiseFrame(200, 150, 21);
const whole = boxOf(0, 0, 200, 150);
const picture = noiseFrame(80, 80, 33);
const pictureBox = boxOf(70, 10, 80, 80);

let store: AssetStore;
let image: ShapeDraft;

beforeEach(async () => {
  store = new AssetStore();
  image = { kind: 'image', box: pictureBox, asset: store.add(await frameBitmap(picture)).id };
});

afterEach(() => {
  store.dispose();
});

const docOf = (...drafts: ShapeDraft[]): AnnotationDoc => drafts.reduce(addShape, emptyDoc);
const withoutMosaics = (doc: AnnotationDoc): AnnotationDoc => ({
  ...doc,
  shapes: doc.shapes.filter((s) => s.kind !== 'mosaic'),
});

function composed(doc: AnnotationDoc, area: Box = whole) {
  return { data: composeBase(frame, doc, store, area), width: area.width };
}

function survivors(doc: AnnotationDoc, box: Box, area: Box = whole): string[] {
  const masked = composed(doc, area);
  const bare = composed(withoutMosaics(doc), area);
  const origin = regionOf(doc);
  const inArea = intersect({ ...box, x: box.x + origin.x, y: box.y + origin.y }, area);
  if (!inArea) throw new Error('the mosaic is not in the area');
  const raw = { data: copyRows(frame, area), width: area.width };
  return [...samePixels(masked, bare, inArea, area), ...samePixels(masked, raw, inArea, area)];
}

function regionOf(doc: AnnotationDoc): { x: number; y: number } {
  return doc.region ?? { x: 0, y: 0 };
}

function randomAreas(count: number, seed: number): Box[] {
  let s = seed >>> 0;
  const next = (limit: number): number => {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    return s % limit;
  };
  return Array.from({ length: count }, () => {
    const x = next(190);
    const y = next(140);
    return boxOf(x, y, 1 + next(200 - x), 1 + next(150 - y));
  });
}

describe.each(MODES)('base layer with an image under %s', (mode) => {
  const mosaic = (box: Box, block = 12): ShapeDraft => ({ ...draft.mosaic(box, mode), block });

  it('draws the image with its own pixels over the frame', () => {
    const out = composed(docOf(image));
    for (const [x, y] of [
      [0, 0],
      [41, 37],
      [79, 79],
    ] as const) {
      expect(pixel(out, 70 + x, 10 + y)).toEqual(pixel(picture, x, y));
    }
    expect(samePixels(out, frame, whole)).toHaveLength(200 * 150 - 80 * 80);
  });

  it('leaves no pixel of the image or of the frame inside a mosaic that follows the image', () => {
    const box = boxOf(50, 30, 61, 49);
    const doc = docOf(image, mosaic(box));
    expect(survivors(doc, box)).toEqual([]);
    const bare = composed(docOf(image));
    expect(samePixels(composed(doc), bare, whole)).toHaveLength(200 * 150 - 61 * 49);
  });

  it('leaves none for any size and intensity at the edges of the image and of the frame', () => {
    const corners = [
      [70, 10],
      [149, 89],
      [100, 40],
      [0, 0],
      [199, 149],
      [64, 85],
    ] as const;
    for (const block of [4, 12, 30]) {
      for (const size of [1, 2, block - 1, block, block + 1, 2 * block + 1]) {
        for (const [x, y] of corners) {
          const box = intersect(boxOf(x - (size >> 1), y - (size >> 1), size, size), whole) as Box;
          const found = survivors(docOf(image, mosaic(box, block)), box);
          expect(found, `${size}px at ${x},${y} block ${block}`).toEqual([]);
        }
      }
    }
  });

  it('keeps an image that was inserted after a mosaic on top of it', () => {
    const box = boxOf(50, 30, 61, 49);
    const out = composed(docOf(mosaic(box), image));
    expect(pixel(out, 90, 50)).toEqual(pixel(picture, 20, 40));
    expect(samePixels(out, frame, boxOf(50, 30, 20, 49))).toEqual([]);
  });

  it('gives the same blocks for any cut, also where the blocks of a mosaic reach an earlier one', () => {
    const first = boxOf(60, 20, 40, 40);
    const second = boxOf(90, 30, 36, 36);
    const doc = docOf(image, mosaic(first, 20), mosaic(second, 12));
    const full = { ...whole, data: composeBase(frame, doc, store, whole) };
    const cuts = [boxOf(100, 40, 60, 60), boxOf(96, 36, 10, 10), boxOf(101, 31, 1, 1)];
    for (const area of [...cuts, ...randomAreas(40, 5)]) {
      const out = composeBase(frame, doc, store, area);
      expect(out, JSON.stringify(area)).toEqual(copyRows(full, area));
    }
    expect(survivors(doc, second, boxOf(100, 40, 60, 60))).toEqual([]);
    expect(survivors(doc, first, boxOf(96, 36, 10, 10))).toEqual([]);
  });

  it('gives a cropped document the pixels of the same part of the uncropped one', () => {
    const doc = docOf(image, mosaic(boxOf(60, 20, 40, 40), 20), mosaic(boxOf(90, 30, 37, 36)));
    const full = { ...whole, data: composeBase(frame, doc, store, whole) };
    for (const crop of [boxOf(100, 40, 60, 60), boxOf(75, 25, 30, 20), boxOf(140, 80, 40, 40)]) {
      const cropped = applyCrop(doc, crop, measure);
      const out = composeBase(frame, cropped, store, crop);
      expect(out, JSON.stringify(crop)).toEqual(copyRows(full, crop));
    }
    const twice = applyCrop(
      applyCrop(doc, boxOf(80, 20, 100, 100), measure),
      boxOf(15, 15, 40, 40),
      measure,
    );
    const out = composeBase(frame, twice, store, boxOf(95, 35, 40, 40));
    expect(out).toEqual(copyRows(full, boxOf(95, 35, 40, 40)));
  });
});

describe.each(MODES)('export of an image under a %s mosaic', (mode) => {
  async function leaks(doc: AnnotationDoc): Promise<string[]> {
    const area = doc.region ?? whole;
    const masked = await editorExport(frame, doc, store);
    const bare = await editorExport(frame, withoutMosaics(doc), store);
    const raw = { data: copyRows(frame, area), width: area.width };
    const found: string[] = [];
    for (const shape of doc.shapes) {
      if (shape.kind !== 'mosaic') continue;
      const visible = intersect(shape.box, wholeOf(area));
      if (!visible) continue;
      found.push(...samePixels(masked, bare, visible), ...samePixels(masked, raw, visible));
    }
    return found;
  }

  async function redacting() {
    const engine = editing(frame, store, mode);
    engine.insertImage(store.add(await frameBitmap(picture)), whole);
    expect(engine.doc.shapes[0]).toMatchObject({ kind: 'image', box: boxOf(60, 35, 80, 80) });
    place(engine, 'mosaic', { x: 100, y: 60 }, { x: 161, y: 109 });
    return engine;
  }

  it('leaves no pixel of the image inside the mosaic after the image was moved and the move undone', async () => {
    const engine = await redacting();
    const placed = await editorExport(frame, engine.doc, store);
    expect(await leaks(engine.doc)).toEqual([]);
    engine.pointerDown({ x: 70, y: 50 }, noMods);
    engine.pointerMove({ x: 95, y: 70 }, noMods);
    expect((await editorExport(frame, engine.doc, store)).data).toEqual(placed.data);
    engine.pointerUp({ x: 95, y: 70 }, noMods);
    expect(engine.doc.shapes[0]).toMatchObject({ kind: 'image', box: boxOf(85, 55, 80, 80) });
    const moved = await editorExport(frame, engine.doc, store);
    expect(moved.data).not.toEqual(placed.data);
    expect(await leaks(engine.doc)).toEqual([]);
    engine.undo();
    expect((await editorExport(frame, engine.doc, store)).data).toEqual(placed.data);
    expect(await leaks(engine.doc)).toEqual([]);
    engine.redo();
    expect((await editorExport(frame, engine.doc, store)).data).toEqual(moved.data);
    expect(await leaks(engine.doc)).toEqual([]);
  });

  it('leaves none where the crop edge cuts a block and two mosaics overlap across that edge', async () => {
    const engine = await redacting();
    place(engine, 'mosaic', { x: 150, y: 90 }, { x: 190, y: 140 });
    const uncropped = await editorExport(frame, engine.doc, store);
    expect(await leaks(engine.doc)).toEqual([]);
    const crop = boxOf(90, 50, 70, 60);
    engine.crop(crop);
    expect(engine.doc.shapes).toHaveLength(3);
    const out = await editorExport(frame, engine.doc, store);
    expect([out.width, out.height]).toEqual([70, 60]);
    expect(out.data).toEqual(part(uncropped, crop));
    expect(await leaks(engine.doc)).toEqual([]);
    engine.undo();
    expect((await editorExport(frame, engine.doc, store)).data).toEqual(uncropped.data);
  });

  it('hides the image under a mosaic and shows an image that was inserted later', async () => {
    const engine = await redacting();
    const asset = store.add(await frameBitmap(noiseFrame(30, 30, 4)));
    engine.insertImage(asset, boxOf(100, 60, 40, 40));
    expect(engine.doc.shapes[2]).toMatchObject({ kind: 'image', box: boxOf(105, 65, 30, 30) });
    const out = await editorExport(frame, engine.doc, store);
    expect(pixel(out, 110, 70)).toEqual(pixel(noiseFrame(30, 30, 4), 5, 5));
    const under = await editorExport(
      frame,
      { ...engine.doc, shapes: engine.doc.shapes.slice(0, 2) },
      store,
    );
    expect(samePixels(out, under, boxOf(100, 60, 61, 49))).toHaveLength(61 * 49 - 30 * 30);
  });
});
