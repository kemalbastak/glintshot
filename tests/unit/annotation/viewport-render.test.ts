import Konva from 'konva';
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { ChromeRenderer, HANDLES, KonvaRenderer, handlePoint } from '../../../src/annotation';
import type { Box, Viewport } from '../../../src/annotation';
import { SELECTION_CHROME } from '../../../src/annotation/style';
import { installKonvaStub, stubCanvas } from '../../setup/konva-stub';
import { boxOf, docOf, draft, measure } from '../../setup/shapes';

let restoreKonva: () => void;

beforeAll(() => {
  restoreKonva = installKonvaStub();
});

afterAll(() => {
  restoreKonva();
});

afterEach(() => {
  vi.restoreAllMocks();
  for (const stage of [...Konva.stages]) stage.destroy();
  document.body.replaceChildren();
});

function layerOnStage(config: Konva.LayerConfig = {}): Konva.Layer {
  const container = document.createElement('div');
  document.body.appendChild(container);
  const layer = new Konva.Layer(config);
  new Konva.Stage({ container, width: 400, height: 300 }).add(layer);
  return layer;
}

const placement = (layer: Konva.Layer) => ({ ...layer.position(), zoom: layer.scale() });
const centre = (node: Konva.Node) => ({
  x: node.x() + node.width() / 2,
  y: node.y() + node.height() / 2,
});
const view: Viewport = { zoom: 4, x: -30, y: 12 };
const badViews: Viewport[] = [
  { zoom: 0, x: 0, y: 0 },
  { zoom: -1, x: 0, y: 0 },
  { zoom: Number.NaN, x: 0, y: 0 },
  { zoom: 1, x: Number.POSITIVE_INFINITY, y: 0 },
  { zoom: 1, x: 0, y: Number.NaN },
];
const area = boxOf(0, 0, 400, 300);
const box = boxOf(50, 60, 100, 80);

describe('KonvaRenderer.setViewport', () => {
  it('places its layer and goes back to where the host had put it', () => {
    const layer = layerOnStage({ x: 5, y: 6, scaleX: 0.5, scaleY: 0.5 });
    const renderer = new KonvaRenderer(layer, { scale: 2 });
    renderer.setViewport(view);
    expect(placement(layer)).toEqual({ x: -30, y: 12, zoom: { x: 4, y: 4 } });
    renderer.setViewport({ zoom: 1, x: 0, y: 0 });
    renderer.setViewport(null);
    expect(placement(layer)).toEqual({ x: 5, y: 6, zoom: { x: 0.5, y: 0.5 } });
    layer.position({ x: 7, y: 8 });
    renderer.setViewport(view);
    renderer.setViewport(null);
    expect(placement(layer)).toEqual({ x: 7, y: 8, zoom: { x: 0.5, y: 0.5 } });
  });

  it('computes no pixels and keeps every node', () => {
    const layer = layerOnStage();
    const renderer = new KonvaRenderer(layer, { scale: 2 });
    const data = new Uint8ClampedArray(400 * 300 * 4);
    renderer.setFrame(stubCanvas(), { data, width: 400, height: 300 });
    renderer.render(docOf(draft.mosaic(box), draft.rect(box)), null);
    const nodes = [...layer.getChildren()];
    const createCanvas = vi.spyOn(Konva.Util, 'createCanvasElement');
    for (let zoom = 1; zoom < 8; zoom += 1) renderer.setViewport({ zoom, x: zoom * 3, y: -zoom });
    expect(createCanvas).not.toHaveBeenCalled();
    expect([...layer.getChildren()]).toEqual(nodes);
  });

  it('rejects a viewport that cannot be drawn and keeps the last one', () => {
    const layer = layerOnStage();
    const renderer = new KonvaRenderer(layer, { scale: 2 });
    renderer.setViewport(view);
    for (const bad of badViews) expect(() => renderer.setViewport(bad)).toThrow(RangeError);
    expect(placement(layer)).toEqual({ x: -30, y: 12, zoom: { x: 4, y: 4 } });
  });
});

describe('ChromeRenderer in a viewport', () => {
  it('keeps the size of its handles on screen at every zoom', () => {
    const layer = layerOnStage();
    const chrome = new ChromeRenderer(layer, { scale: 2, measure });
    const doc = docOf(draft.rect(box));
    const sizeOnScreen = (zoom: number) => (layer.getChildren()[1]?.width() ?? 0) * zoom;
    chrome.render(doc, null, 1);
    for (const zoom of [0.1, 1, 8]) {
      chrome.setViewport({ zoom, x: 7, y: 8 });
      expect(placement(layer)).toEqual({ x: 7, y: 8, zoom: { x: zoom, y: zoom } });
      expect(layer.getChildren()).toHaveLength(9);
      expect(sizeOnScreen(zoom)).toBeCloseTo(SELECTION_CHROME.handleCssPx);
      expect(centre(layer.getChildren()[1] as Konva.Node).x).toBeCloseTo(50);
    }
    chrome.setViewport(null);
    expect(sizeOnScreen(1)).toBe(2 * SELECTION_CHROME.handleCssPx);
    expect(() => chrome.setViewport(badViews[0] as Viewport)).toThrow(RangeError);
  });

  it('keeps its nodes while the view is only panned', () => {
    const layer = layerOnStage();
    const chrome = new ChromeRenderer(layer, { scale: 2, measure });
    chrome.setViewport(view);
    chrome.render(docOf(draft.rect(box)), null, 1);
    chrome.renderCrop(box, area);
    const nodes = [...layer.getChildren()];
    chrome.setViewport({ ...view, x: 90 });
    expect(layer.getChildren().every((node, i) => node === nodes[i])).toBe(true);
    expect(layer.x()).toBe(90);
  });
});

describe('crop chrome', () => {
  function cropOn(crop: Box) {
    const layer = layerOnStage();
    const chrome = new ChromeRenderer(layer, { scale: 2, measure });
    chrome.renderCrop(crop, area);
    return { layer, chrome };
  }

  it('dims everything outside the crop and draws its outline and eight handles', () => {
    const { layer } = cropOn(box);
    const [dim, outline, ...handles] = layer.getChildren();
    expect(dim?.getClassName()).toBe('Path');
    expect(dim?.getAttrs()).toMatchObject({
      fillRule: 'evenodd',
      data: 'M0 0h400v300h-400ZM50 60h100v80h-100Z',
    });
    expect(outline?.getAttrs()).toMatchObject(box);
    expect(handles.map(centre)).toEqual(HANDLES.map((handle) => handlePoint(box, handle)));
    expect(layer.getChildren().every((node) => !node.listening())).toBe(true);
  });

  it('brightens only the part of the crop that lies on the image', () => {
    const dimOf = (crop: Box) => cropOn(crop).layer.findOne<Konva.Path>('Path')?.data();
    expect(dimOf(boxOf(-50, 60, 100, 900))).toBe('M0 0h400v300h-400ZM0 60h50v240h-50Z');
    expect(dimOf(boxOf(500, 60, 100, 80))).toBe('M0 0h400v300h-400Z');
  });

  it('keeps the size of its handles on screen when the zoom changes', () => {
    const { layer, chrome } = cropOn(box);
    chrome.setViewport(view);
    const handle = layer.getChildren()[2] as Konva.Node;
    expect(handle.width() * view.zoom).toBeCloseTo(SELECTION_CHROME.handleCssPx);
  });

  it('follows the crop, leaves the selection alone and goes away', () => {
    const { layer, chrome } = cropOn(box);
    chrome.render(docOf(draft.rect(boxOf(1, 2, 30, 30))), null, 1);
    expect(layer.getChildren()).toHaveLength(19);
    chrome.renderCrop(boxOf(10, 20, 30, 40), area);
    expect(layer.getChildren()).toHaveLength(19);
    expect(layer.find('Path')).toHaveLength(1);
    chrome.renderCrop(null, area);
    expect(layer.getChildren()).toHaveLength(9);
    chrome.renderCrop(box, area);
    chrome.render(docOf(), null, null);
    expect(layer.getChildren()).toHaveLength(10);
    chrome.destroy();
    expect(layer.getChildren()).toHaveLength(0);
    chrome.setViewport(view);
    expect(layer.getChildren()).toHaveLength(0);
  });
});
