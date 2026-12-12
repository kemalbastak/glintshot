import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { addShape, AssetStore, emptyDoc, exportSelection } from '../../src/annotation';
import type { AnnotationDoc, ShapeDraft } from '../../src/annotation';
import { frameBitmap, noiseFrame, pixel, solidFrame, stageFactory } from '../setup/canvas';
import { editing, editorExport, wholeOf } from '../setup/export';
import { boxOf } from '../setup/shapes';

const gray = [200, 200, 200, 255];
const blue = [30, 60, 220, 255];
const coral = [255, 90, 95, 255];
const frame = solidFrame(120, 80, gray);

let store: AssetStore;

beforeEach(() => {
  store = new AssetStore();
});

afterEach(() => {
  store.dispose();
});

const docOf = (...drafts: ShapeDraft[]): AnnotationDoc => drafts.reduce(addShape, emptyDoc);

async function solidImage(width: number, height: number, box = boxOf(20, 10, 40, 30)) {
  const asset = store.add(await frameBitmap(solidFrame(width, height, blue)));
  return { kind: 'image', box, asset: asset.id } as const;
}

describe('image export', () => {
  it('composites an opaque solid image at its stored scale with tolerance 0', async () => {
    const out = await editorExport(frame, docOf(await solidImage(10, 10)), store);
    expect([out.width, out.height]).toEqual([120, 80]);
    const wrong: string[] = [];
    for (let y = 0; y < 80; y += 1) {
      for (let x = 0; x < 120; x += 1) {
        const inside = x >= 20 && x < 60 && y >= 10 && y < 40;
        if (pixel(out, x, y).join() !== (inside ? blue : gray).join()) wrong.push(`${x},${y}`);
      }
    }
    expect(wrong).toEqual([]);
  });

  it('copies the pixels of an image that is shown at its own size', async () => {
    const picture = noiseFrame(30, 20, 8);
    const asset = store.add(await frameBitmap(picture));
    const doc = docOf({ kind: 'image', box: boxOf(50, 40, 30, 20), asset: asset.id });
    const out = await editorExport(noiseFrame(120, 80, 2), doc, store);
    const wrong: string[] = [];
    for (let y = 0; y < 20; y += 1) {
      for (let x = 0; x < 30; x += 1) {
        if (pixel(out, 50 + x, 40 + y).join() !== pixel(picture, x, y).join()) {
          wrong.push(`${x},${y}`);
        }
      }
    }
    expect(wrong).toEqual([]);
  });

  it('draws every vector shape above the image, also one that was drawn before it', async () => {
    const rect: ShapeDraft = {
      kind: 'rect',
      box: boxOf(30, 20, 60, 40),
      color: '#FF5A5F',
      strokeWidth: 4,
    };
    const out = await editorExport(frame, docOf(rect, await solidImage(10, 10)), store);
    expect(pixel(out, 30, 30)).toEqual(coral);
    expect(pixel(out, 45, 20)).toEqual(coral);
    expect(pixel(out, 45, 30)).toEqual(blue);
  });

  it('cuts an image at the selection and at the frame', async () => {
    const image = await solidImage(10, 10, boxOf(100, 60, 40, 40));
    const out = await exportSelection(
      {
        frame,
        selection: boxOf(90, 50, 50, 50),
        doc: docOf(image),
        scale: 1,
        retina2x: true,
        assets: store,
      },
      stageFactory,
    );
    expect([out.width, out.height]).toEqual([30, 30]);
    expect([pixel(out, 9, 9), pixel(out, 10, 10), pixel(out, 29, 29)]).toEqual([gray, blue, blue]);
  });

  it('exports an image that the engine inserted, and none after the undo', async () => {
    const engine = editing(frame, store);
    const asset = store.add(await frameBitmap(solidFrame(40, 20, blue)));
    engine.insertImage(asset, wholeOf(frame));
    const [shape] = engine.doc.shapes;
    expect(shape).toMatchObject({ kind: 'image', box: boxOf(40, 30, 40, 20) });
    const out = await editorExport(frame, engine.doc, store);
    expect([pixel(out, 40, 30), pixel(out, 79, 49), pixel(out, 39, 30)]).toEqual([
      blue,
      blue,
      gray,
    ]);
    engine.undo();
    const undone = await editorExport(frame, engine.doc, store);
    expect(pixel(undone, 40, 30)).toEqual(gray);
  });

  it('fails for an image whose asset is not given instead of exporting without it', async () => {
    const doc = docOf(await solidImage(10, 10));
    await expect(editorExport(frame, doc)).rejects.toThrow(RangeError);
    const made: unknown[] = [];
    const counting = (w: number, h: number) => {
      made.push(null);
      return stageFactory(w, h);
    };
    const input = { frame, selection: wholeOf(frame), doc, scale: 1, retina2x: true };
    await expect(exportSelection(input, counting)).rejects.toThrow(RangeError);
    expect(made).toHaveLength(0);
  });
});
