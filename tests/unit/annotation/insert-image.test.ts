import { describe, expect, it, vi } from 'vitest';
import { AssetStore, type ImageAsset } from '../../../src/annotation/assets';
import { MAX_SHAPES } from '../../../src/annotation/document';
import type { AnnotationEngine } from '../../../src/annotation/engine';
import { sameContent } from '../../../src/annotation/fingerprint';
import type { Box } from '../../../src/annotation/types';
import { bounds, click, drag, drawn, engineWith, shapeById } from '../../setup/engine';
import { bitmapOf } from '../../setup/images';
import { boxOf, noMods } from '../../setup/shapes';

function setup() {
  const assets = new AssetStore();
  const engine = engineWith('rect', assets);
  const image = (width: number, height: number): ImageAsset => assets.add(bitmapOf(width, height));
  return { assets, engine, image };
}

const lastBox = (engine: AnnotationEngine): Box | undefined => {
  const shape = engine.doc.shapes.at(-1);
  return shape?.kind === 'image' ? shape.box : undefined;
};

const closed = (asset: ImageAsset): boolean =>
  vi.mocked((asset.source as ImageBitmap).close).mock.calls.length > 0;

describe('inserting an image', () => {
  it('adds a selected image shape in one undo step and switches to the select tool', () => {
    const { engine, image } = setup();
    const before = engine.doc;
    const asset = image(100, 60);
    const listener = vi.fn();
    engine.subscribe(listener);
    expect(engine.insertImage(asset, bounds)).toBe(true);
    const [shape] = engine.doc.shapes;
    expect(shape).toEqual({
      id: shape?.id,
      kind: 'image',
      asset: asset.id,
      box: boxOf(150, 120, 100, 60),
    });
    expect(engine.snapshot).toMatchObject({
      tool: 'select',
      selected: shape?.id,
      canDelete: true,
      shapeCount: 1,
    });
    expect(listener).toHaveBeenCalledTimes(1);
    const after = engine.doc;
    engine.undo();
    expect(engine.doc).toBe(before);
    expect(engine.snapshot).toMatchObject({ selected: null, canUndo: false, canRedo: true });
    engine.redo();
    expect(engine.doc).toBe(after);
  });

  it('fits a large image into four fifths of the visible part and never enlarges one', () => {
    const { engine, image } = setup();
    for (const [width, height, visible, box] of [
      [800, 600, bounds, boxOf(40, 30, 320, 240)],
      [1000, 100, bounds, boxOf(40, 134, 320, 32)],
      [100, 1000, bounds, boxOf(188, 30, 24, 240)],
      [200, 200, boxOf(100, 50, 100, 100), boxOf(110, 60, 80, 80)],
      [10, 10, boxOf(100, 50, 100, 100), boxOf(145, 95, 10, 10)],
    ] as const) {
      engine.insertImage(image(width, height), visible);
      expect(lastBox(engine), `${width}x${height}`).toEqual(box);
    }
  });

  it('places the image on whole pixels, at one pixel or more', () => {
    const { engine, image } = setup();
    engine.insertImage(image(333, 777), boxOf(10.3, 20.7, 101.9, 77.7));
    expect(Object.values(lastBox(engine) ?? {}).every(Number.isInteger)).toBe(true);
    engine.insertImage(image(16_000, 1), bounds);
    expect(lastBox(engine)).toEqual(boxOf(40, 150, 320, 1));
    engine.insertImage(image(1, 16_000), bounds);
    expect(lastBox(engine)).toEqual(boxOf(200, 30, 1, 240));
  });

  it('centres on the part of the image that is in view', () => {
    const { engine, image } = setup();
    engine.insertImage(image(100, 100), boxOf(300, -500, 900, 600));
    expect(lastBox(engine)).toEqual(boxOf(310, 10, 80, 80));
    engine.insertImage(image(100, 100), boxOf(900, 900, 50, 50));
    expect(lastBox(engine)).toEqual(boxOf(150, 100, 100, 100));
  });

  it('keeps the ratio of the image when it is resized and keeps it selected', () => {
    const { engine, image } = setup();
    engine.insertImage(image(100, 60), bounds);
    const id = engine.snapshot.selected ?? -1;
    drag(engine, { x: 250, y: 180 }, { x: 300, y: 180 });
    expect(shapeById(engine, id)).toMatchObject({ kind: 'image', box: boxOf(150, 120, 150, 90) });
    drag(engine, { x: 200, y: 150 }, { x: 210, y: 160 });
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(160, 130, 150, 90) });
    expect(engine.snapshot.selected).toBe(id);
    engine.undo();
    engine.undo();
    expect(lastBox(engine)).toEqual(boxOf(150, 120, 100, 60));
    engine.undo();
    expect(engine.doc.shapes).toEqual([]);
  });

  it('makes the document differ from a saved one until it is undone', () => {
    const { engine, image } = setup();
    const saved = engine.doc;
    engine.insertImage(image(100, 60), bounds);
    expect(sameContent(engine.doc, saved)).toBe(false);
    engine.undo();
    expect(sameContent(engine.doc, saved)).toBe(true);
  });

  it('keeps a text that is being typed as a step of its own', () => {
    const { engine, image } = setup();
    engine.setTool('text');
    click(engine, { x: 10, y: 10 });
    engine.setTextFlush(() => engine.commitText('typed'));
    engine.insertImage(image(100, 60), bounds);
    expect(engine.doc.shapes.map((s) => s.kind)).toEqual(['text', 'image']);
    engine.undo();
    expect(engine.doc.shapes.map((s) => s.kind)).toEqual(['text']);
  });

  it('drops a drag that is under way', () => {
    const { engine, image } = setup();
    engine.pointerDown({ x: 10, y: 10 }, noMods);
    engine.pointerMove({ x: 60, y: 60 }, noMods);
    const listener = vi.fn();
    engine.subscribe(listener);
    engine.insertImage(image(100, 60), bounds);
    expect(listener).toHaveBeenLastCalledWith(expect.anything(), engine.doc, null);
    engine.pointerUp({ x: 60, y: 60 }, noMods);
    expect(engine.doc.shapes.map((s) => s.kind)).toEqual(['image']);
  });

  it('refuses an image in a full document and frees it', () => {
    const { assets, engine, image } = setup();
    engine.setTool('step');
    for (let i = 0; i < MAX_SHAPES; i += 1) click(engine, { x: 10, y: 10 });
    const before = engine.doc;
    const asset = image(100, 60);
    expect(engine.insertImage(asset, bounds)).toBe(false);
    expect(engine.doc).toBe(before);
    expect(engine.snapshot).toMatchObject({ tool: 'step', selected: null });
    expect(assets.get(asset.id)).toBeUndefined();
  });

  it('rejects an image that is not in its store and a bad visible part', () => {
    const { engine, image } = setup();
    const before = engine.doc;
    const asset = image(100, 60);
    expect(() => engineWith().insertImage(asset, bounds)).toThrow(RangeError);
    expect(() => engine.insertImage({ ...asset, id: asset.id + 1 }, bounds)).toThrow(RangeError);
    for (const bad of [Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(() => engine.insertImage(asset, { ...bounds, width: bad })).toThrow(RangeError);
      expect(() => engine.insertImage(asset, { ...bounds, x: bad })).toThrow(RangeError);
    }
    expect(engine.doc).toBe(before);
  });

  it('does nothing after dispose', () => {
    const { engine, image } = setup();
    const before = engine.doc;
    engine.dispose();
    expect(engine.insertImage(image(100, 60), bounds)).toBe(false);
    expect(engine.doc).toBe(before);
  });
});

describe('releasing images', () => {
  it('keeps an image that undo or redo can bring back', () => {
    const { engine, image } = setup();
    const asset = image(100, 60);
    engine.insertImage(asset, bounds);
    engine.deleteSelected();
    drawn(engine, 'rect', { x: 10, y: 10 }, { x: 50, y: 50 });
    expect(closed(asset)).toBe(false);
    for (let i = 0; i < 3; i += 1) engine.undo();
    expect(engine.doc.shapes).toEqual([]);
    expect(closed(asset)).toBe(false);
  });

  it('frees an image whose insertion was undone and replaced', () => {
    const { assets, engine, image } = setup();
    const asset = image(100, 60);
    engine.insertImage(asset, bounds);
    engine.undo();
    drawn(engine, 'rect', { x: 10, y: 10 }, { x: 50, y: 50 });
    expect(closed(asset)).toBe(true);
    expect(assets.get(asset.id)).toBeUndefined();
  });

  it('frees a deleted image once the history has forgotten it', () => {
    const { engine, image } = setup();
    const kept = image(20, 20);
    const deleted = image(100, 60);
    engine.insertImage(kept, bounds);
    engine.insertImage(deleted, bounds);
    engine.deleteSelected();
    engine.setTool('step');
    for (let i = 0; i < 199; i += 1) click(engine, { x: 10, y: 10 });
    expect(closed(deleted)).toBe(false);
    click(engine, { x: 10, y: 10 });
    expect(closed(deleted)).toBe(true);
    expect(closed(kept)).toBe(false);
  });

  it('leaves an image alone that waits for its insertion', () => {
    const { engine, image } = setup();
    engine.insertImage(image(20, 20), bounds);
    const waiting = image(100, 60);
    drawn(engine, 'rect', { x: 10, y: 10 }, { x: 50, y: 50 });
    expect(engine.insertImage(waiting, bounds)).toBe(true);
    expect(closed(waiting)).toBe(false);
  });

  it('keeps an undone image that is inserted again while a text is being typed', () => {
    const { assets, engine, image } = setup();
    const asset = image(100, 60);
    engine.insertImage(asset, bounds);
    engine.undo();
    engine.setTool('text');
    click(engine, { x: 10, y: 10 });
    engine.setTextFlush(() => engine.commitText('typed'));
    engine.insertImage(asset, bounds);
    expect(engine.doc.shapes.map((s) => s.kind)).toEqual(['text', 'image']);
    expect(closed(asset)).toBe(false);
    expect(assets.get(asset.id)).toBe(asset);
  });
});
