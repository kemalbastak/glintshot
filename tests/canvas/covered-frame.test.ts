import Konva from 'konva';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { AssetStore, KonvaRenderer, applyCrop, emptyDoc, intersect } from '../../src/annotation';
import type { AnnotationDoc, Box, MosaicMode, Shape, ShapeDraft } from '../../src/annotation';
import { composeBase } from '../../src/annotation/base-layer';
import { isBaseShape } from '../../src/annotation/document';
import { copyRows } from '../../src/annotation/mosaic';
import { MosaicDraft, type ComposeBand } from '../../src/annotation/renderer/mosaic-draft';
import { frameBitmap, frameCanvas, noiseFrame, samePixels, stageFactory } from '../setup/canvas';
import { editorExport, wholeOf } from '../setup/export';
import { randomIn } from '../setup/pixels';
import { MODES } from '../setup/redaction';
import { drawInSoftware, drawnSources, sourceDifference } from '../setup/screen';
import { boxOf, docOf, draft, measure } from '../setup/shapes';

const frame = noiseFrame(160, 120, 3);
const picture = { width: 57, height: 43 };
const crop = boxOf(13, 17, 101, 77);

let store: AssetStore;

beforeEach(async () => {
  store = new AssetStore();
  store.add(await frameBitmap(noiseFrame(picture.width, picture.height, 8)));
});

afterEach(() => {
  store.dispose();
});

const mosaicOf = (box: Box, block: number, mode?: MosaicMode): ShapeDraft => ({
  ...draft.mosaic(box, mode),
  block,
});

const wholeDraft = (compose: ComposeBand): MosaicDraft => new MosaicDraft(compose, Infinity);

function screen() {
  const layer = new Konva.Layer({ listening: false });
  layer.getCanvas().setPixelRatio(1);
  const stage = stageFactory(160, 120);
  stage.add(layer);
  const renderer = new KonvaRenderer(layer, { scale: 1, assets: store, draft: wholeDraft });
  renderer.setFrame(frameCanvas(frame), frame);
  const shown = ({ width, height }: Box): Uint8ClampedArray => {
    layer.draw();
    const ctx = layer.getCanvas()._canvas.getContext('2d');
    if (!ctx) throw new Error('2d canvas context unavailable');
    return ctx.getImageData(0, 0, width, height).data;
  };
  const close = (): void => {
    renderer.destroy();
    stage.destroy();
  };
  return { layer, renderer, shown, close };
}

function differences(a: ArrayLike<number>, b: ArrayLike<number>): number {
  let count = Math.abs(a.length - b.length);
  for (let i = 0; i < Math.min(a.length, b.length); i += 1) count += a[i] === b[i] ? 0 : 1;
  return count;
}

function covered(doc: AnnotationDoc): AnnotationDoc | null {
  const last = doc.shapes.map(({ kind }) => kind).lastIndexOf('mosaic');
  return last < 0 ? null : { ...doc, shapes: doc.shapes.slice(0, last + 1) };
}

function outsideDraft(image: ImageData, area: Box, { x, y, width, height }: Box): ImageData {
  const out = new ImageData(new Uint8ClampedArray(image.data), image.width, image.height);
  const cover = intersect(
    { x: x - 1 + area.x, y: y - 1 + area.y, width: width + 2, height: height + 2 },
    area,
  );
  if (!cover) return out;
  for (let row = cover.y - area.y; row < cover.y - area.y + cover.height; row += 1) {
    const from = (row * out.width + cover.x - area.x) * 4;
    for (let i = from; i < from + cover.width * 4; i += 4) out.data.set([128, 128, 128, 255], i);
  }
  return out;
}

function randomEdits(seed: number): () => AnnotationDoc {
  let state = seed;
  const random = (limit: number): number => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return (state >>> 8) % limit;
  };
  const box = (): Box => boxOf(random(200) - 30, random(150) - 25, 1 + random(90), 1 + random(70));
  const boxFor = (kind: ShapeDraft['kind']): Box =>
    kind === 'image' ? { ...box(), ...picture } : box();
  const shape = (): ShapeDraft =>
    random(10) < 6
      ? mosaicOf(box(), 2 + random(14), MODES[random(3)])
      : draft.image(boxFor('image'));
  const past: AnnotationDoc[] = [emptyDoc];
  return () => {
    const doc = past.at(-1) ?? emptyDoc;
    const { shapes, nextId } = doc;
    const chosen = random(Math.max(1, shapes.length));
    const edit = random(100);
    if (edit < 40 || shapes.length === 0) {
      const added = { ...shape(), id: nextId } as Shape;
      past.push({ ...doc, nextId: nextId + 1, shapes: [...shapes, added] });
    } else if (edit < 65) {
      const moved = (s: Shape): Shape => ({ ...s, box: boxFor(s.kind) }) as Shape;
      past.push({ ...doc, shapes: shapes.map((s, i) => (i === chosen ? moved(s) : s)) });
    } else if (edit < 75) {
      past.push({ ...doc, shapes: shapes.filter((_, i) => i !== chosen) });
    } else if (edit < 80 && !doc.region) {
      past.push(applyCrop(doc, crop, measure));
    } else {
      past.pop();
    }
    return past.at(-1) ?? emptyDoc;
  };
}

describe('the covered frame', () => {
  it('has the same pixels after any edits as when it is painted at once, and so has the export', async () => {
    drawInSoftware();
    const found: string[] = [];
    let compared = 0;
    for (let run = 1; run <= 40; run += 1) {
      const next = randomEdits(run * 7919);
      const { layer, renderer, shown, close } = screen();
      for (let step = 1; step <= 25; step += 1) {
        const doc = next();
        renderer.render(doc, null);
        const area = doc.region ?? wholeOf(frame);
        const base = covered(doc);
        if (!base) continue;
        compared += 1;
        const { width, height } = area;
        const expected = new ImageData(composeBase(frame, base, store, area), width, height);
        const atOnce = sourceDifference(drawnSources(layer).slice(0, 1), [expected]);
        if (atOnce) found.push(`run ${run}, step ${step}: ${atOnce}`);
        if (step % 5 > 0) continue;
        const out = await editorExport(frame, doc, store);
        const values = differences(shown(area), out.data);
        if (values > 0) found.push(`run ${run}, step ${step}: ${values} values of the export`);
      }
      close();
    }
    expect(compared).toBeGreaterThan(500);
    expect(found).toEqual([]);
  });

  it('holds the same pixels around a mosaic that is being drawn and neutral ones under it', () => {
    drawInSoftware();
    const found: string[] = [];
    for (let run = 1; run <= 20; run += 1) {
      const next = randomEdits(run * 6997);
      const random = randomIn(run);
      const { layer, renderer, close } = screen();
      for (let step = 1; step <= 25; step += 1) {
        const doc = next();
        const area = doc.region ?? wholeOf(frame);
        const base = { ...doc, shapes: doc.shapes.filter(isBaseShape) };
        const { width, height } = area;
        const composed = new ImageData(composeBase(frame, base, store, area), width, height);
        for (let move = 0; move < random(4); move += 1) {
          const box = boxOf(random(width - 9), random(height - 9), 1 + random(8), 1 + random(8));
          const large = { ...box, width: width - box.x, height: height - box.y };
          const at = move % 2 === 0 ? large : box;
          renderer.render(doc, mosaicOf(at, 9, 'blur'));
          layer.draw();
          const [shown] = drawnSources(layer);
          const wrong = sourceDifference(shown ? [shown] : [], [outsideDraft(composed, area, at)]);
          if (wrong) found.push(`run ${run}, step ${step}, move ${move}: ${wrong}`);
        }
        if (random(2) === 0) continue;
        renderer.render(doc, null);
        const left = covered(doc);
        if (!left) continue;
        const expected = new ImageData(composeBase(frame, left, store, area), width, height);
        const wrong = sourceDifference(drawnSources(layer).slice(0, 1), [expected]);
        if (wrong) found.push(`run ${run}, step ${step}, released: ${wrong}`);
      }
      close();
    }
    expect(found).toEqual([]);
  });

  it('keeps two overlapping mosaics as they are when an image is inserted after them', async () => {
    drawInSoftware();
    const before = docOf(mosaicOf(boxOf(10, 10, 60, 50), 16), mosaicOf(boxOf(37, 31, 60, 50), 12));
    const above = { x: 101, y: 72, ...picture };
    const image = { ...draft.image(above), id: 3 } as Shape;
    const mosaic = { ...draft.mosaic(above), id: 4 } as Shape;
    const both = boxOf(10, 10, 87, 71);
    const pixels = (doc: AnnotationDoc): Uint8ClampedArray => composeBase(frame, doc, store, both);
    const { renderer, shown, close } = screen();
    renderer.render(before, null);
    const placed = copyRows({ ...wholeOf(frame), data: shown(wholeOf(frame)) }, both);
    for (const added of [[image], [image, mosaic]]) {
      const doc = { ...before, shapes: [...before.shapes, ...added] };
      expect(differences(pixels(doc), pixels(before))).toBe(0);
      renderer.render(doc, null);
      const screenPixels = shown(wholeOf(frame));
      expect(differences(copyRows({ ...wholeOf(frame), data: screenPixels }, both), placed)).toBe(
        0,
      );
      const out = await editorExport(frame, doc, store);
      expect(differences(screenPixels, out.data)).toBe(0);
    }
    close();
  });

  const [left, right] = [boxOf(10, 10, 60, 50), boxOf(37, 31, 60, 50)];
  const elsewhere = boxOf(110, 90, 30, 25);
  const image = draft.image({ x: 60, y: 50, ...picture });
  const pixelated = [mosaicOf(left, 16), mosaicOf(elsewhere, 12, 'blur'), mosaicOf(right, 12)];
  it.each<[string, ShapeDraft[]]>([
    ['Blur over Solid', [mosaicOf(left, 16, 'solid'), mosaicOf(right, 12, 'blur')]],
    ['Solid over Blur', [mosaicOf(left, 16, 'blur'), mosaicOf(right, 12, 'solid')]],
    ['Pixelate over Pixelate with a Blur elsewhere', pixelated],
    ['the same with an image on top', [...pixelated, image]],
    ['Pixelate after an image', [image, mosaicOf(right, 12)]],
    ['Blur after an image', [image, mosaicOf(right, 12, 'blur')]],
  ])('shows %s as the export holds it, layer by layer', async (_name, stack) => {
    drawInSoftware();
    const { renderer, shown, close } = screen();
    let below = await editorExport(frame, emptyDoc, store);
    for (const [index, added] of stack.entries()) {
      if (added.kind !== 'mosaic' && added.kind !== 'image') throw new Error(added.kind);
      const doc = docOf(...stack.slice(0, index + 1));
      renderer.render(doc, null);
      const out = await editorExport(frame, doc, store);
      expect(differences(shown(wholeOf(frame)), out.data), `layer ${index}`).toBe(0);
      const { width, height } = added.box;
      const kept = samePixels(out, below, wholeOf(frame)).length;
      const keptInside = samePixels(out, below, added.box).length;
      expect(kept - keptInside, `beside layer ${index}`).toBe(160 * 120 - width * height);
      below = out;
    }
    close();
  });
});
