import Konva from 'konva';
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { ChromeRenderer, KonvaRenderer } from '../../../src/annotation';
import type { AnnotationDoc, ArrowStyle, Shape, ShapeDraft } from '../../../src/annotation';
import { moveShape } from '../../../src/annotation/transform';
import { installKonvaStub, stubCanvas } from '../../setup/konva-stub';
import { arrowOf, boxOf, docOf, draft, measure } from '../../setup/shapes';

let restoreKonva: () => void;

beforeAll(() => {
  restoreKonva = installKonvaStub();
});

afterAll(() => {
  restoreKonva();
});

afterEach(() => {
  for (const stage of [...Konva.stages]) stage.destroy();
  document.body.replaceChildren();
});

function layerOnStage(): Konva.Layer {
  const container = document.createElement('div');
  document.body.appendChild(container);
  const layer = new Konva.Layer();
  new Konva.Stage({ container, width: 400, height: 300 }).add(layer);
  return layer;
}

function rendererWithFrame(): { layer: Konva.Layer; renderer: KonvaRenderer } {
  const layer = layerOnStage();
  const renderer = new KonvaRenderer(layer, { scale: 2 });
  const data = new Uint8ClampedArray(400 * 300 * 4);
  renderer.setFrame(stubCanvas(), { data, width: 400, height: 300 });
  return { layer, renderer };
}

const classes = (layer: Konva.Layer): string[] => layer.getChildren().map((n) => n.getClassName());
const nth = (doc: AnnotationDoc, index: number): Shape => doc.shapes[index] as Shape;
const box = boxOf(50, 60, 100, 80);

describe('rendering a shape that is being transformed', () => {
  it('moves the node of a vector shape in place and keeps its position in the stack', () => {
    const { layer, renderer } = rendererWithFrame();
    const everyVector: ShapeDraft[] = [
      draft.rect(box),
      draft.ellipse(box),
      draft.line({ x: 50, y: 60 }, { x: 90, y: 90 }),
      draft.arrow({ x: 50, y: 60 }, { x: 90, y: 90 }),
      draft.pen(50, 60, 90, 90),
      draft.highlighter(50, 60, 90, 90),
      draft.text({ x: 50, y: 60 }, 'ab'),
      draft.step({ x: 50, y: 60 }),
    ];
    const doc = docOf(...everyVector);
    renderer.render(doc, null);
    const nodes = [...layer.getChildren()];
    const places = nodes.map((node) => JSON.stringify(node.attrs));
    for (const [i, shape] of doc.shapes.entries()) {
      renderer.render(doc, moveShape(shape, 30, 20));
      expect(layer.getChildren()).toHaveLength(nodes.length);
      const replaced = layer.getChildren().filter((node, at) => node !== nodes[at]);
      expect(replaced, shape.kind).toHaveLength(0);
      expect(JSON.stringify(nodes[i + 1]?.attrs), shape.kind).not.toBe(places[i + 1]);
      renderer.render(doc, null);
      expect(JSON.stringify(nodes[i + 1]?.attrs), shape.kind).toBe(places[i + 1]);
    }
  });

  it('draws an arrow whose style changes like one that always had that style', () => {
    const { layer, renderer } = rendererWithFrame();
    const inStyle = (style: ArrowStyle) =>
      docOf(arrowOf({ x: 50, y: 60 }, { x: 90, y: 90 }, { style, bend: 0.2 }));
    const look = (on: Konva.Layer) => {
      const node = on.findOne('Arrow') as Konva.Arrow;
      return [node.points(), node.bezier(), node.pointerAtBeginning()];
    };
    const styles: ArrowStyle[] = ['straight', 'curved', 'double'];
    const fresh = styles.map((style) => {
      const other = rendererWithFrame();
      other.renderer.render(inStyle(style), null);
      return look(other.layer);
    });
    expect(fresh.map(([, ...flags]) => flags)).toEqual([
      [false, false],
      [true, false],
      [false, true],
    ]);
    for (const from of styles) {
      for (const [i, to] of styles.entries()) {
        renderer.render(inStyle(from), null);
        renderer.render(inStyle(to), null);
        expect(look(layer), `${from} to ${to}`).toEqual(fresh[i]);
      }
    }
  });

  it('builds a new node when an id comes back as another kind of shape', () => {
    const { layer, renderer } = rendererWithFrame();
    for (const [shape, kind] of [
      [draft.text({ x: 50, y: 60 }, 'ab'), 'Text'],
      [draft.ellipse(box), 'Ellipse'],
      [draft.rect(box), 'Rect'],
    ] as const) {
      renderer.render(docOf(shape), null);
      expect(classes(layer)).toEqual(['Image', kind]);
    }
  });

  it('resizes the badge of a step with its number', () => {
    const { layer, renderer } = rendererWithFrame();
    const doc = docOf(draft.step({ x: 50, y: 60 }));
    renderer.render(doc, null);
    renderer.render(doc, { ...nth(doc, 0), radius: 40 } as Shape);
    const badge = layer.getChildren()[1] as Konva.Group;
    expect(badge.findOne('Circle')?.getAttr('radius')).toBe(40);
    expect(badge.findOne('Text')?.getAttr('fontSize')).toBe(40);
    expect(badge.findOne('Text')?.getAttr('text')).toBe('1');
  });

  it('keeps the pixels of a mosaic in place and moves only an outline', () => {
    const { layer, renderer } = rendererWithFrame();
    const doc = docOf(draft.mosaic(box), draft.rect(box));
    renderer.render(doc, null);
    const paint = vi.fn();
    const covered = (layer.getChildren()[0] as Konva.Image).image() as HTMLCanvasElement;
    (covered.getContext('2d') as CanvasRenderingContext2D).putImageData = paint;
    for (const dx of [5, 10, 15]) renderer.render(doc, moveShape(nth(doc, 0), dx, 0));
    expect(classes(layer)).toEqual(['Image', 'Rect', 'Rect']);
    expect(paint).not.toHaveBeenCalled();
    expect(layer.getChildren()[2]?.position()).toEqual({ x: 65, y: 60 });
    const moved = { ...doc, shapes: [moveShape(nth(doc, 0), 15, 0), nth(doc, 1)] };
    renderer.render(moved, null);
    expect(classes(layer)).toEqual(['Image', 'Rect']);
    expect(paint.mock.calls.map(([, x, y]: number[]) => [x, y])).toEqual([
      [50, 60],
      [65, 60],
    ]);
  });
});

describe('ChromeRenderer', () => {
  const chromeOn = (layer: Konva.Layer) => new ChromeRenderer(layer, { scale: 2, measure });

  it('draws an outline and the handles of the selected shape only', () => {
    const layer = layerOnStage();
    const chrome = chromeOn(layer);
    const doc = docOf(draft.rect(box), draft.arrow({ x: 10, y: 20 }, { x: 90, y: 40 }));
    chrome.render(doc, null, null);
    expect(layer.getChildren()).toHaveLength(0);
    chrome.render(doc, null, 1);
    const [outline, ...handles] = layer.getChildren();
    expect(outline?.getAttrs()).toMatchObject(box);
    expect(handles).toHaveLength(8);
    const [first] = handles as Konva.Rect[];
    expect((first?.x() ?? 0) + (first?.width() ?? 0) / 2).toBe(50);
    expect((first?.y() ?? 0) + (first?.height() ?? 0) / 2).toBe(60);
    expect(layer.getChildren().every((node) => !node.listening())).toBe(true);
    chrome.render(doc, null, 2);
    expect(layer.getChildren()).toHaveLength(2);
    chrome.render(doc, null, null);
    expect(layer.getChildren()).toHaveLength(0);
  });

  it('follows the selected shape during a drag and ignores the preview of a new shape', () => {
    const layer = layerOnStage();
    const chrome = chromeOn(layer);
    const doc = docOf(draft.mosaic(box), draft.rect(box));
    chrome.render(doc, moveShape(nth(doc, 0), 12, 0), 1);
    expect(layer.getChildren()[0]?.position()).toEqual({ x: 62, y: 60 });
    chrome.render(doc, moveShape(nth(doc, 1), 12, 0), 1);
    expect(layer.getChildren()[0]?.position()).toEqual({ x: 50, y: 60 });
    chrome.render(doc, draft.rect(boxOf(0, 0, 5, 5)), 1);
    expect(layer.getChildren()[0]?.position()).toEqual({ x: 50, y: 60 });
  });

  it('keeps its nodes while the selected shape stays the same and clears them on destroy', () => {
    const layer = layerOnStage();
    const chrome = chromeOn(layer);
    const doc = docOf(draft.rect(box));
    chrome.render(doc, null, 1);
    const [outline] = layer.getChildren();
    chrome.render(doc, null, 1);
    expect(layer.getChildren()[0]).toBe(outline);
    chrome.destroy();
    expect(layer.getChildren()).toHaveLength(0);
    chrome.render(doc, null, 1);
    expect(layer.getChildren()).toHaveLength(9);
  });

  it('rejects a bad scale', () => {
    expect(() => new ChromeRenderer(new Konva.Layer(), { scale: 0 })).toThrow(RangeError);
  });
});
