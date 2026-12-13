import { describe, expect, it, vi } from 'vitest';
import { AssetStore } from '../../../src/annotation/assets';
import { MIN_CROP_PX, applyCrop, clampCrop } from '../../../src/annotation/crop';
import type { AnnotationDoc } from '../../../src/annotation/document';
import type { AnnotationEngine } from '../../../src/annotation/engine';
import { moveShape } from '../../../src/annotation/transform';
import type { Box, ShapeDraft } from '../../../src/annotation/types';
import { bounds, click, drag, drawn, engineWith, shapeById, written } from '../../setup/engine';
import { bitmapOf } from '../../setup/images';
import { arrowOf, boxOf, docOf, draft, measure, noMods } from '../../setup/shapes';

const box = boxOf(60, 50, 40, 30);
const everyDraft: ShapeDraft[] = [
  draft.rect(box),
  draft.ellipse(box),
  draft.mosaic(box),
  draft.image(box),
  draft.line({ x: 60, y: 50 }, { x: 90, y: 70 }),
  draft.arrow({ x: 60, y: 50 }, { x: 90, y: 70 }),
  draft.pen(60, 50, 90, 70),
  draft.highlighter(60, 50, 90, 70),
  draft.text({ x: 60, y: 50 }, 'abcd'),
  draft.step({ x: 60, y: 50 }),
];

const kinds = (doc: AnnotationDoc): string[] => doc.shapes.map((s) => s.kind);

function mosaicsOnFrame({ shapes, region }: AnnotationDoc): Box[] {
  return shapes.flatMap((s) =>
    s.kind === 'mosaic'
      ? [{ ...s.box, x: s.box.x + (region?.x ?? 0), y: s.box.y + (region?.y ?? 0) }]
      : [],
  );
}

describe('clampCrop', () => {
  it('accepts 8x8 and refuses anything smaller after rounding', () => {
    expect(MIN_CROP_PX).toBe(8);
    expect(clampCrop(boxOf(10, 10, 8, 8), bounds)).toEqual(boxOf(10, 10, 8, 8));
    expect(clampCrop(boxOf(10, 10, 7, 7), bounds)).toBeNull();
    expect(clampCrop(boxOf(10, 10, 7, 50), bounds)).toBeNull();
    expect(clampCrop(boxOf(10, 10, 50, 7), bounds)).toBeNull();
    expect(clampCrop(boxOf(10, 10, 7.6, 7.6), bounds)).toEqual(boxOf(10, 10, 8, 8));
    expect(clampCrop(boxOf(10, 10, 7.4, 7.4), bounds)).toBeNull();
  });

  it('rounds to whole pixels and cuts at the bounds', () => {
    expect(clampCrop(boxOf(10.4, 20.6, 30.3, 40.2), bounds)).toEqual(boxOf(10, 21, 31, 40));
    expect(clampCrop(boxOf(-50, -50, 900, 900), bounds)).toEqual(bounds);
    expect(clampCrop(boxOf(390.2, 290.2, 50, 50), bounds)).toEqual(boxOf(390, 290, 10, 10));
    expect(clampCrop(boxOf(395, 100, 50, 50), bounds)).toBeNull();
    expect(clampCrop(boxOf(500, 100, 50, 50), bounds)).toBeNull();
  });

  it('refuses a box without a finite size', () => {
    for (const bad of [Number.NaN, Number.NEGATIVE_INFINITY, Number.POSITIVE_INFINITY]) {
      for (const key of ['x', 'y', 'width', 'height'] as const) {
        expect(clampCrop({ ...box, [key]: bad }, bounds), `${key} ${bad}`).toBeNull();
      }
    }
  });
});

describe('applyCrop', () => {
  it('shifts every kind of shape by the crop origin and stores the region', () => {
    const doc = docOf(...everyDraft);
    const cropped = applyCrop(doc, boxOf(20, 10, 200, 100), measure);
    expect(cropped).toEqual({
      nextId: doc.nextId,
      region: boxOf(20, 10, 200, 100),
      shapes: doc.shapes.map((shape) => moveShape(shape, -20, -10)),
    });
  });

  it('adds a second crop to the origin of the first', () => {
    const doc = docOf(draft.rect(box));
    const once = applyCrop(doc, boxOf(20, 10, 200, 100), measure);
    const twice = applyCrop(once, boxOf(5, 6, 80, 70), measure);
    expect(twice).toEqual(applyCrop(doc, boxOf(25, 16, 80, 70), measure));
  });

  it('drops a shape that lies fully outside and keeps one that reaches in', () => {
    const crop = boxOf(100, 100, 100, 100);
    const reaching = [
      draft.rect(boxOf(40, 120, 59, 20)),
      draft.line({ x: 120, y: 99 }, { x: 180, y: 99 }),
      draft.image(boxOf(199, 199, 50, 50)),
    ];
    const outside = [
      draft.rect(boxOf(40, 120, 57, 20)),
      draft.line({ x: 120, y: 98 }, { x: 180, y: 98 }),
      draft.image(boxOf(200, 100, 50, 50)),
      draft.text({ x: 120, y: 210 }, 'abcd'),
    ];
    const doc = docOf(...outside, ...reaching);
    expect(applyCrop(doc, crop, measure).shapes.map((s) => s.id)).toEqual([5, 6, 7]);
  });

  it('keeps a pen stroke whose curve bulges into the crop', () => {
    const crop = boxOf(100, 0, 100, 100);
    const bulging = draft.pen(20, 60, 95, 10, 95, 90, 20, 40);
    const corner = draft.pen(20, 60, 40, 10, 40, 90, 20, 40);
    const straight = draft.pen(95, 10, 95, 90);
    const doc = docOf(bulging, corner, straight);
    expect(applyCrop(doc, crop, measure).shapes.map((s) => s.id)).toEqual([1]);
  });

  it('keeps a curved arrow that only bulges into the crop, with its bend', () => {
    const [a, b] = [
      { x: 50, y: 150 },
      { x: 250, y: 150 },
    ];
    const doc = docOf(arrowOf(a, b, { style: 'curved', bend: 0.4 }), arrowOf(a, b));
    const cropped = applyCrop(doc, boxOf(100, 60, 90, 60), measure);
    const moved = { a: { x: -50, y: 90 }, b: { x: 150, y: 90 } };
    expect(cropped.shapes).toEqual([{ ...doc.shapes[0], ...moved }]);
  });

  it('keeps a mosaic outside the crop, so that a larger crop finds it again', () => {
    const doc = docOf(
      draft.mosaic(boxOf(10, 10, 50, 40)),
      draft.mosaic(boxOf(80, 80, 50, 50)),
      draft.rect(boxOf(10, 10, 20, 20)),
    );
    const cropped = applyCrop(doc, boxOf(100, 100, 100, 100), measure);
    expect(kinds(cropped)).toEqual(['mosaic', 'mosaic']);
    const moved = applyCrop(cropped, boxOf(40, 50, 60, 50), measure);
    const reset = applyCrop(moved, boxOf(-140, -150, 400, 300), measure);
    expect(reset.region).toEqual(bounds);
    for (const step of [cropped, moved, reset]) {
      expect(mosaicsOnFrame(step)).toEqual(mosaicsOnFrame(doc));
    }
  });

  it('keeps the same shapes when only the far edges are cropped', () => {
    const doc = docOf(...everyDraft);
    const cropped = applyCrop(doc, boxOf(0, 0, 300, 200), measure);
    expect(cropped.shapes.every((shape, i) => shape === doc.shapes[i])).toBe(true);
  });
});

describe('engine.crop', () => {
  function engineWithShapes(): AnnotationEngine {
    const engine = engineWith();
    drawn(engine, 'rect', { x: 110.3, y: 90.7 }, { x: 160.1, y: 130.9 });
    drawn(engine, 'mosaic', { x: 80, y: 80 }, { x: 180, y: 180 });
    drawn(engine, 'step', { x: 20, y: 20 }, { x: 20, y: 20 });
    drawn(engine, 'step', { x: 150, y: 120 }, { x: 150, y: 120 });
    return engine;
  }

  it('is one undo step that restores the document and the region', () => {
    const engine = engineWithShapes();
    const original = engine.doc;
    const before = structuredClone(original);
    const listener = vi.fn();
    engine.subscribe(listener);
    expect(engine.crop(boxOf(99.8, 60.2, 200, 150))).toBe(true);
    expect(listener).toHaveBeenCalledTimes(1);
    expect(engine.doc.region).toEqual(boxOf(100, 60, 200, 150));
    expect(kinds(engine.doc)).toEqual(['rect', 'mosaic', 'step']);
    const after = structuredClone(engine.doc);
    engine.undo();
    expect(engine.doc).toBe(original);
    expect(engine.doc).toEqual(before);
    expect(engine.bounds).toEqual(bounds);
    engine.redo();
    expect(engine.doc).toEqual(after);
    expect(engine.bounds).toEqual(boxOf(0, 0, 200, 150));
  });

  it('refuses a crop that is too small and changes nothing', () => {
    const engine = engineWithShapes();
    click(engine, { x: 120, y: 165 });
    const before = engine.doc;
    const listener = vi.fn();
    engine.subscribe(listener);
    for (const bad of [boxOf(10, 10, 7, 7), boxOf(900, 0, 50, 50), boxOf(Number.NaN, 0, 50, 50)]) {
      expect(engine.crop(bad)).toBe(false);
    }
    expect(engine.doc).toBe(before);
    expect(engine.snapshot.selected).not.toBeNull();
    expect(listener).not.toHaveBeenCalled();
    expect(engine.crop(boxOf(10, 10, 8, 8))).toBe(true);
  });

  it('leaves no undo step when the crop is the whole image', () => {
    const engine = engineWith();
    const before = engine.doc;
    expect(engine.crop(boxOf(-0.3, 0.4, 400.2, 299.8))).toBe(true);
    expect(engine.doc).toBe(before);
    engine.crop(boxOf(50, 50, 100, 100));
    const cropped = engine.doc;
    expect(engine.crop(boxOf(0, 0, 100, 100))).toBe(true);
    expect(engine.doc).toBe(cropped);
    engine.undo();
    expect(engine.snapshot.canUndo).toBe(false);
  });

  it('stays inside the visible part, also for a second crop', () => {
    const engine = engineWith();
    engine.crop(boxOf(300, 200, 900, 900));
    expect(engine.doc.region).toEqual(boxOf(300, 200, 100, 100));
    engine.crop(boxOf(-50, 20, 90, 900));
    expect(engine.doc.region).toEqual(boxOf(300, 220, 40, 80));
    expect(engine.bounds).toEqual(boxOf(0, 0, 40, 80));
  });

  it('limits new shapes, inserted images and the pointer to the visible part', () => {
    const assets = new AssetStore();
    const engine = engineWith('select', assets);
    engine.crop(boxOf(100, 100, 200, 100));
    engine.insertImage(assets.add(bitmapOf(100, 100)), bounds);
    expect(engine.doc.shapes).toMatchObject([{ kind: 'image', box: boxOf(60, 10, 80, 80) }]);
    const rect = drawn(engine, 'rect', { x: 150, y: 50 }, { x: 900, y: 900 });
    expect(shapeById(engine, rect)).toMatchObject({ box: boxOf(150, 50, 50, 50) });
    const mosaic = drawn(engine, 'mosaic', { x: -40, y: -40 }, { x: 30, y: 30 });
    expect(shapeById(engine, mosaic)).toMatchObject({ box: boxOf(0, 0, 30, 30) });
  });

  it('clears the selection, also when it is undone or redone', () => {
    const engine = engineWithShapes();
    click(engine, { x: 120, y: 165 });
    expect(engine.snapshot.selected).not.toBeNull();
    engine.crop(boxOf(100, 60, 200, 150));
    expect(engine.snapshot).toMatchObject({ selected: null, canDelete: false });
    click(engine, { x: 20, y: 105 });
    expect(engine.snapshot.selected).not.toBeNull();
    engine.undo();
    expect(engine.snapshot.selected).toBeNull();
    click(engine, { x: 120, y: 165 });
    expect(engine.snapshot.selected).not.toBeNull();
    engine.redo();
    expect(engine.snapshot.selected).toBeNull();
  });

  it('keeps a text that is being typed and drops a drag', () => {
    const engine = engineWith('text');
    click(engine, { x: 120, y: 120 });
    engine.setTextFlush(() => engine.commitText('typed'));
    engine.crop(boxOf(100, 100, 200, 100));
    expect(engine.doc.shapes).toMatchObject([{ kind: 'text', at: { x: 20, y: 20 } }]);
    engine.undo();
    expect(engine.doc).toMatchObject({ region: null, shapes: [{ at: { x: 120, y: 120 } }] });
    engine.setTool('rect');
    engine.pointerDown({ x: 120, y: 120 }, noMods);
    engine.pointerMove({ x: 160, y: 160 }, noMods);
    const listener = vi.fn();
    engine.subscribe(listener);
    engine.crop(boxOf(100, 100, 200, 100));
    expect(listener).toHaveBeenLastCalledWith(expect.anything(), engine.doc, null);
    const cropped = engine.doc;
    engine.pointerUp({ x: 60, y: 60 }, noMods);
    expect(engine.doc).toBe(cropped);
  });

  it('does nothing after dispose', () => {
    const engine = engineWith();
    const before = engine.doc;
    engine.dispose();
    expect(engine.crop(boxOf(50, 50, 100, 100))).toBe(false);
    expect(engine.doc).toBe(before);
  });
});

describe('a mosaic at the edge of a crop', () => {
  function cropped(): { engine: AnnotationEngine; id: number } {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    engine.crop(boxOf(100, 100, 200, 100));
    return { engine, id };
  }

  it('keeps its hidden part when it is moved', () => {
    const { engine, id } = cropped();
    drag(engine, { x: 20, y: 20 }, { x: 50, y: 30 });
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(-20, -40, 100, 100) });
  });

  it('keeps its hidden part when another side is resized', () => {
    const { engine, id } = cropped();
    click(engine, { x: 20, y: 20 });
    drag(engine, { x: 50, y: 10 }, { x: 80, y: 10 });
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(-50, -50, 130, 100) });
  });

  it('keeps its hidden part when a side just outside the crop is resized', () => {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 156, y: 150 });
    engine.crop(boxOf(0, 0, 150, 200));
    click(engine, { x: 100, y: 100 });
    drag(engine, { x: 148, y: 100 }, { x: 150, y: 100 });
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(50, 50, 108, 100) });
  });

  it('stops at the edge of the full image', () => {
    const engine = engineWith();
    const near = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    const far = drawn(engine, 'mosaic', { x: 290, y: 180 }, { x: 380, y: 270 });
    engine.crop(boxOf(30, 30, 300, 200));
    drag(engine, { x: 110, y: 110 }, { x: 0, y: 0 });
    expect(shapeById(engine, near)).toMatchObject({ box: boxOf(-30, -30, 100, 100) });
    drag(engine, { x: 265, y: 155 }, { x: 300, y: 200 });
    expect(shapeById(engine, far)).toMatchObject({ box: boxOf(280, 180, 90, 90) });
  });

  it('cannot be selected while it is fully hidden, but stays in the document', () => {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 98, y: 98 });
    engine.crop(boxOf(100, 50, 200, 100));
    click(engine, { x: 2, y: 20 });
    expect(engine.snapshot.selected).toBeNull();
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(-50, 0, 48, 48) });
  });

  it('covers the same pixels of the image after any crops that leave it alone', () => {
    let seed = 20261212;
    const next = (limit: number): number => {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return (seed / 4294967296) * limit;
    };
    for (let round = 0; round < 100; round += 1) {
      const engine = engineWith();
      for (let i = 0; i < 4; i += 1) {
        const [x, y] = [next(380), next(280)];
        drawn(engine, 'mosaic', { x, y }, { x: x + 2 + next(90), y: y + 2 + next(90) });
      }
      written(engine, { x: next(350), y: next(250) }, 'ab');
      const covered = mosaicsOnFrame(engine.doc);
      for (let i = 0; i < 3; i += 1) {
        const { width, height } = engine.bounds;
        engine.crop(boxOf(next(width / 2), next(height / 2), 9 + next(width), 9 + next(height)));
        expect(mosaicsOnFrame(engine.doc), `round ${round}`).toEqual(covered);
      }
      const { region } = engine.doc;
      const back = boxOf(-(region?.x ?? 0), -(region?.y ?? 0), 400, 300);
      expect(mosaicsOnFrame(applyCrop(engine.doc, back, measure))).toEqual(covered);
    }
  });
});
