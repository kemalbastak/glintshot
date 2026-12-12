import Konva from 'konva';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { applyCrop, AssetStore, KonvaRenderer } from '../../../src/annotation';
import type { AnnotationDoc, Shape, ShapeDraft } from '../../../src/annotation';
import { moveShape } from '../../../src/annotation/transform';
import { bitmapOf } from '../../setup/images';
import { installKonvaStub, stubCanvas } from '../../setup/konva-stub';
import { boxOf, docOf, draft, measure } from '../../setup/shapes';

let restoreKonva: () => void;
let store: AssetStore;
let layer: Konva.Layer;
let renderer: KonvaRenderer;

beforeAll(() => {
  restoreKonva = installKonvaStub();
});

afterAll(() => {
  restoreKonva();
});

beforeEach(() => {
  store = new AssetStore();
  store.add(bitmapOf(80, 60));
  const container = document.createElement('div');
  document.body.appendChild(container);
  layer = new Konva.Layer();
  new Konva.Stage({ container, width: 400, height: 300 }).add(layer);
  renderer = new KonvaRenderer(layer, { scale: 2, assets: store });
  const data = new Uint8ClampedArray(400 * 300 * 4);
  renderer.setFrame(stubCanvas(), { data, width: 400, height: 300 });
});

afterEach(() => {
  vi.restoreAllMocks();
  for (const stage of [...Konva.stages]) stage.destroy();
  document.body.replaceChildren();
  store.dispose();
});

const classes = (): string[] => layer.getChildren().map((n) => n.getClassName());
const nth = (doc: AnnotationDoc, index: number): Shape => doc.shapes[index] as Shape;
const placed = (index: number) => {
  const node = layer.getChildren()[index];
  return { ...node?.position(), ...node?.size() };
};
const imageBox = boxOf(50, 60, 80, 60);
const mosaicBox = boxOf(100, 90, 60, 48);
const image: ShapeDraft = draft.image(imageBox);
const mosaic: ShapeDraft = draft.mosaic(mosaicBox);

describe('images on screen', () => {
  it('draws an image from its asset at its box, under every vector shape', () => {
    renderer.render(docOf(draft.rect(boxOf(0, 0, 9, 9)), image), null);
    expect(classes()).toEqual(['Image', 'Image', 'Rect']);
    const node = layer.getChildren()[1] as Konva.Image;
    expect(placed(1)).toEqual(imageBox);
    expect(node.image()).toBe(store.get(1)?.source);
    expect(node.listening()).toBe(false);
  });

  it('moves an image without a mosaic after it in place while it is dragged', () => {
    const doc = docOf(mosaic, image);
    renderer.render(doc, null);
    const nodes = [...layer.getChildren()];
    const createCanvas = vi.spyOn(Konva.Util, 'createCanvasElement');
    renderer.render(doc, moveShape(nth(doc, 1), 30, 20));
    expect([...layer.getChildren()]).toEqual(nodes);
    expect(placed(2)).toEqual(boxOf(80, 80, 80, 60));
    renderer.render(doc, null);
    expect(placed(2)).toEqual(imageBox);
    expect(createCanvas).not.toHaveBeenCalled();
  });

  it('moves only an outline for an image that has a mosaic after it', () => {
    const doc = docOf(image, mosaic);
    renderer.render(doc, null);
    const nodes = [...layer.getChildren()];
    for (const dx of [10, 20, 30]) renderer.render(doc, moveShape(nth(doc, 0), dx, 0));
    expect(classes()).toEqual(['Image', 'Image', 'Image', 'Rect']);
    expect(layer.getChildren().slice(0, 3)).toEqual(nodes);
    expect(placed(1)).toEqual(imageBox);
    expect(layer.getChildren()[3]?.position()).toEqual({ x: 80, y: 60 });
    const moved = { ...doc, shapes: [moveShape(nth(doc, 0), 30, 0), nth(doc, 1)] };
    renderer.render(moved, null);
    expect(classes()).toEqual(['Image', 'Image', 'Image']);
    expect(placed(1)).toEqual(boxOf(80, 60, 80, 60));
    expect(layer.getChildren()[2]).not.toBe(nodes[2]);
  });

  it('fails for an image whose asset is gone instead of leaving it out', () => {
    store.release(1);
    expect(() => renderer.render(docOf(image), null)).toThrow(RangeError);
  });
});

describe('base patches', () => {
  it('computes a mosaic again only when an image or a mosaic before it changes', () => {
    const doc = docOf(image, mosaic, draft.rect(boxOf(5, 5, 20, 20)), image);
    renderer.render(doc, null);
    expect(classes()).toEqual(['Image', 'Image', 'Image', 'Image', 'Rect']);
    const patch = layer.getChildren()[2];
    const swap = (index: number, shape: Shape): AnnotationDoc => ({
      ...doc,
      shapes: doc.shapes.map((s, i) => (i === index ? shape : s)),
    });
    renderer.render(swap(2, moveShape(nth(doc, 2), 9, 9)), null);
    renderer.render(swap(3, moveShape(nth(doc, 3), 9, 9)), null);
    renderer.render(doc, draft.rect(boxOf(1, 1, 5, 5)));
    renderer.setViewport({ zoom: 3, x: 4, y: 5 });
    expect(layer.getChildren()[2]).toBe(patch);
    renderer.render(swap(0, moveShape(nth(doc, 0), 9, 9)), null);
    expect(classes()).toEqual(['Image', 'Image', 'Image', 'Image', 'Rect']);
    expect(layer.getChildren()[2]).not.toBe(patch);
  });

  it('keeps the patch of an earlier mosaic when a later one is added or moved', () => {
    const doc = docOf(mosaic, draft.mosaic(boxOf(120, 100, 60, 48)));
    renderer.render(doc, null);
    const [, first, second] = layer.getChildren();
    const moved = { ...doc, shapes: [nth(doc, 0), moveShape(nth(doc, 1), 12, 0)] };
    renderer.render(moved, null);
    expect(layer.getChildren()[1]).toBe(first);
    expect(layer.getChildren()[2]).not.toBe(second);
    const earlier = { ...doc, shapes: [moveShape(nth(doc, 0), 12, 0), nth(doc, 1)] };
    renderer.render(earlier, null);
    expect(layer.getChildren()[1]).not.toBe(first);
    expect(layer.getChildren()[2]).not.toBe(second);
  });

  it('reaches past the mosaic so that no edge of the patch lies on hidden pixels', () => {
    renderer.render(docOf(mosaic, draft.mosaic(boxOf(0, 0, 24, 24))), null);
    const [, inner, corner] = layer.getChildren() as Konva.Image[];
    expect(inner?.position()).toEqual({ x: 100, y: 90 });
    expect(inner?.offsetX()).toBeGreaterThanOrEqual(16);
    expect(inner?.offsetX()).toBe(inner?.offsetY());
    expect(inner?.size()).toEqual({
      width: 60 + 2 * (inner?.offsetX() ?? 0),
      height: 48 + 2 * (inner?.offsetX() ?? 0),
    });
    expect(corner?.position()).toEqual({ x: 0, y: 0 });
    expect(corner?.offset()).toEqual({ x: 0, y: 0 });
    expect(corner?.width()).toBe(24 + (inner?.offsetX() ?? 0));
  });
});

describe('a cropped document on screen', () => {
  const crop = boxOf(90, 70, 200, 150);

  it('shows the region of the frame at the origin and the whole frame again after the undo', () => {
    const doc = docOf(draft.rect(boxOf(100, 80, 30, 30)));
    renderer.render(applyCrop(doc, crop, measure), null);
    const frame = layer.getChildren()[0] as Konva.Image;
    expect(frame.crop()).toEqual(crop);
    expect({ ...frame.position(), ...frame.size() }).toEqual(boxOf(0, 0, 200, 150));
    expect(layer.clip()).toEqual(boxOf(0, 0, 200, 150));
    renderer.render(doc, null);
    expect(frame.size()).toEqual({ width: 400, height: 300 });
    expect(frame.crop().width * frame.crop().height).toBe(0);
    expect([layer.clipWidth(), layer.clipHeight()]).toEqual([undefined, undefined]);
  });

  it('computes a patch again when the region changes around a mosaic that stays the same', () => {
    const doc = docOf(mosaic);
    const cropped = applyCrop(doc, boxOf(0, 0, 130, 120), measure);
    expect(cropped.shapes[0]).toBe(doc.shapes[0]);
    renderer.render(cropped, null);
    const cut = layer.getChildren()[1] as Konva.Image;
    expect(cut.width() - cut.offsetX()).toBe(30);
    renderer.render(doc, null);
    const whole = layer.getChildren()[1] as Konva.Image;
    expect(whole).not.toBe(cut);
    expect(whole.width() - whole.offsetX()).toBeGreaterThanOrEqual(60);
  });

  it('places a mosaic by the region and cuts its patch at the region', () => {
    const cropped = applyCrop(docOf(mosaic, draft.mosaic(boxOf(10, 10, 40, 40))), crop, measure);
    expect(cropped.shapes).toHaveLength(2);
    renderer.render(cropped, null);
    expect(classes()).toEqual(['Image', 'Image']);
    const patch = layer.getChildren()[1] as Konva.Image;
    expect(patch.position()).toEqual({ x: 10, y: 20 });
    expect(patch.offset()).toEqual({ x: 10, y: 20 });
    const whole = docOf(mosaic);
    renderer.render(whole, null);
    expect(layer.getChildren()[1]).not.toBe(patch);
    expect(layer.getChildren()[1]?.position()).toEqual({ x: 100, y: 90 });
  });
});
