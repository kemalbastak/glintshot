import Konva from 'konva';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { applyCrop, AssetStore, KonvaRenderer } from '../../../src/annotation';
import type { AnnotationDoc, Box, Shape, ShapeDraft } from '../../../src/annotation';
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
const frameNode = (): Konva.Image => layer.getChildren()[0] as Konva.Image;
const paintedBoxes = (run: () => void): Box[] => {
  const context = (frameNode().image() as HTMLCanvasElement).getContext('2d');
  if (!context) throw new Error('2d canvas context unavailable');
  const boxes: Box[] = [];
  context.putImageData = ({ width, height }: ImageData, x: number, y: number) => {
    boxes.push(boxOf(x, y, width, height));
  };
  run();
  return boxes;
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
    expect(placed(1)).toEqual(boxOf(80, 80, 80, 60));
    renderer.render(doc, null);
    expect(placed(1)).toEqual(imageBox);
    expect(createCanvas).not.toHaveBeenCalled();
  });

  it('moves only an outline for an image that has a mosaic after it', () => {
    const doc = docOf(image, mosaic);
    renderer.render(doc, null);
    const whileDragged = paintedBoxes(() => {
      for (const dx of [10, 20, 30]) renderer.render(doc, moveShape(nth(doc, 0), dx, 0));
    });
    expect(whileDragged).toEqual([]);
    expect(classes()).toEqual(['Image', 'Rect']);
    expect(layer.getChildren()[1]?.position()).toEqual({ x: 80, y: 60 });
    const moved = { ...doc, shapes: [moveShape(nth(doc, 0), 30, 0), nth(doc, 1)] };
    const afterwards = paintedBoxes(() => renderer.render(moved, null));
    expect(afterwards).toEqual([imageBox, mosaicBox, boxOf(80, 60, 80, 60)]);
    expect(classes()).toEqual(['Image']);
  });

  it('draws an image on its own again once no mosaic follows it', () => {
    const doc = docOf(image, mosaic);
    renderer.render(doc, null);
    expect(classes()).toEqual(['Image']);
    renderer.render({ ...doc, shapes: [nth(doc, 0)] }, null);
    expect(classes()).toEqual(['Image', 'Image']);
    expect(placed(1)).toEqual(imageBox);
  });

  it('fails for an image whose asset is gone instead of leaving it out', () => {
    store.release(1);
    expect(() => renderer.render(docOf(image), null)).toThrow(RangeError);
  });
});

describe('the covered frame', () => {
  it('is painted again only when a mosaic or an image before it changes', () => {
    const doc = docOf(image, mosaic, draft.rect(boxOf(5, 5, 20, 20)), image);
    renderer.render(doc, null);
    expect(classes()).toEqual(['Image', 'Image', 'Rect']);
    const covered = frameNode().image();
    const swap = (index: number, shape: Shape): AnnotationDoc => ({
      ...doc,
      shapes: doc.shapes.map((s, i) => (i === index ? shape : s)),
    });
    const unchanged = paintedBoxes(() => {
      renderer.render(swap(2, moveShape(nth(doc, 2), 9, 9)), null);
      renderer.render(swap(3, moveShape(nth(doc, 3), 9, 9)), null);
      renderer.render(doc, draft.rect(boxOf(1, 1, 5, 5)));
      renderer.setViewport({ zoom: 3, x: 4, y: 5 });
    });
    expect(unchanged).toEqual([]);
    const changed = paintedBoxes(() =>
      renderer.render(swap(0, moveShape(nth(doc, 0), 9, 9)), null),
    );
    expect(changed).toEqual([imageBox, mosaicBox, boxOf(59, 69, 80, 60)]);
    expect(classes()).toEqual(['Image', 'Image', 'Rect']);
    expect(frameNode().image()).toBe(covered);
  });

  it('keeps the pixels of an earlier mosaic when a later one is moved or deleted', () => {
    const later = boxOf(120, 100, 60, 48);
    const doc = docOf(mosaic, draft.mosaic(later));
    renderer.render(doc, null);
    const moved = { ...doc, shapes: [nth(doc, 0), moveShape(nth(doc, 1), 12, 0)] };
    expect(paintedBoxes(() => renderer.render(moved, null))).toEqual([
      later,
      boxOf(132, 100, 60, 48),
    ]);
    const alone = { ...doc, shapes: [nth(doc, 0)] };
    expect(paintedBoxes(() => renderer.render(alone, null))).toEqual([boxOf(132, 100, 60, 48)]);
  });

  it('is painted as a whole after a repaint that failed halfway', () => {
    const doc = docOf(image, mosaic, draft.mosaic(boxOf(200, 90, 60, 48)));
    renderer.render(doc, null);
    const half = frameNode().image();
    const asset = store.get(1);
    vi.spyOn(store, 'get').mockReturnValueOnce(asset).mockReturnValueOnce(undefined);
    const uncovered = { ...doc, shapes: [nth(doc, 0), moveShape(nth(doc, 2), 9, 0)] };
    expect(() => renderer.render(uncovered, null)).toThrow(RangeError);
    renderer.render(doc, null);
    expect(frameNode().image()).not.toBe(half);
  });

  it('takes the place of the frame and gives it back with the last mosaic', () => {
    const source = frameNode().image();
    const doc = docOf(mosaic);
    renderer.render(doc, null);
    const covered = frameNode().image() as HTMLCanvasElement;
    expect(covered).not.toBe(source);
    expect([covered.width, covered.height]).toEqual([400, 300]);
    renderer.render({ ...doc, shapes: [] }, null);
    expect(frameNode().image()).toBe(source);
    expect(covered.width).toBe(0);
  });

  it('is released with the renderer', () => {
    renderer.render(docOf(mosaic), null);
    const covered = frameNode().image() as HTMLCanvasElement;
    expect(covered.width).toBe(400);
    renderer.destroy();
    expect(covered.width).toBe(0);
    expect(renderer.shownFrame).toBeNull();
  });

  it('is there from the first moment of a new frame', () => {
    renderer.render(docOf(mosaic), null);
    const covered = frameNode().image();
    const source = stubCanvas();
    const data = new Uint8ClampedArray(400 * 300 * 4);
    renderer.setFrame(source, { data, width: 400, height: 300 });
    expect(frameNode().image()).not.toBe(source);
    expect(frameNode().image()).not.toBe(covered);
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
    renderer.render(doc, null);
    expect(frame.size()).toEqual({ width: 400, height: 300 });
    expect(frame.crop().width * frame.crop().height).toBe(0);
  });

  it('covers only the region and the whole frame again after the undo', () => {
    const doc = docOf(mosaic);
    const cropped = applyCrop(doc, boxOf(0, 0, 130, 120), measure);
    expect(cropped.shapes[0]).toBe(doc.shapes[0]);
    renderer.render(cropped, null);
    const cut = frameNode().image() as HTMLCanvasElement;
    expect([cut.width, cut.height]).toEqual([130, 120]);
    expect(frameNode().crop().width * frameNode().crop().height).toBe(0);
    expect({ ...frameNode().position(), ...frameNode().size() }).toEqual(boxOf(0, 0, 130, 120));
    renderer.render(doc, null);
    const whole = frameNode().image() as HTMLCanvasElement;
    expect(whole).not.toBe(cut);
    expect([whole.width, whole.height]).toEqual([400, 300]);
    expect(frameNode().size()).toEqual({ width: 400, height: 300 });
  });

  it('paints a mosaic by the region and cuts it at the region', () => {
    const cropped = applyCrop(docOf(mosaic, draft.mosaic(boxOf(80, 60, 40, 40))), crop, measure);
    expect(cropped.shapes).toHaveLength(2);
    renderer.render(cropped, null);
    expect(classes()).toEqual(['Image']);
    const without = { ...cropped, shapes: [nth(cropped, 1)] };
    expect(paintedBoxes(() => renderer.render(without, null))).toEqual([
      boxOf(10, 20, 60, 48),
      boxOf(0, 0, 30, 30),
    ]);
  });
});
