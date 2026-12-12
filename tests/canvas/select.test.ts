import Konva from 'konva';
import { describe, expect, it } from 'vitest';
import {
  AnnotationEngine,
  ChromeRenderer,
  KonvaRenderer,
  exportSelection,
} from '../../src/annotation';
import type { Box, FramePixels, Pt, Shape } from '../../src/annotation';
import { frameCanvas, noiseFrame, pixel, solidFrame, stageFactory } from '../setup/canvas';
import { noMods } from '../setup/shapes';

const SCALE = 2;
const FRAME_BUDGET_MS = 20;

function selecting(frame: FramePixels): AnnotationEngine {
  return new AnnotationEngine({
    scale: SCALE,
    bounds: { x: 0, y: 0, width: frame.width, height: frame.height },
    style: { color: '#FF5A5F', stroke: 'medium', fontSizePt: 18, mosaicIntensity: 2 },
    tool: 'select',
  });
}

function drag(engine: AnnotationEngine, from: Pt, to: Pt): void {
  engine.pointerDown(from, noMods);
  engine.pointerMove(to, noMods);
  engine.pointerUp(to, noMods);
}

function place(engine: AnnotationEngine, tool: 'mosaic' | 'rect', from: Pt, to: Pt): void {
  engine.setTool(tool);
  drag(engine, from, to);
  engine.setTool('select');
}

function mosaicBoxes(shapes: readonly Shape[]): Box[] {
  return shapes.flatMap((s) => (s.kind === 'mosaic' ? [s.box] : []));
}

function unchangedPixels(
  image: { data: ArrayLike<number>; width: number },
  frame: FramePixels,
  box: Box,
): number {
  let same = 0;
  for (let y = box.y; y < box.y + box.height; y += 1) {
    for (let x = box.x; x < box.x + box.width; x += 1) {
      if (pixel(image, x, y).join() === pixel(frame, x, y).join()) same += 1;
    }
  }
  return same;
}

async function exported(engine: AnnotationEngine, frame: FramePixels) {
  return exportSelection(
    { frame, selection: engine.bounds, doc: engine.doc, scale: SCALE, retina2x: true },
    stageFactory,
  );
}

function screen(width: number, height: number, contentScale = 1) {
  const stage = stageFactory(width, height);
  const layers = [0, 1].map(() => {
    const layer = new Konva.Layer({
      listening: false,
      scaleX: contentScale,
      scaleY: contentScale,
    });
    layer.getCanvas().setPixelRatio(1);
    stage.add(layer);
    return layer;
  }) as [Konva.Layer, Konva.Layer];
  return {
    layers,
    renderer: new KonvaRenderer(layers[0], { scale: SCALE }),
    chrome: new ChromeRenderer(layers[1], { scale: SCALE }),
  };
}

describe('select tool', () => {
  it('no operation lets the frame through a mosaic that is still in the document', async () => {
    const frame = noiseFrame(300, 200, 5);
    const engine = selecting(frame);
    place(engine, 'mosaic', { x: 24, y: 24 }, { x: 96, y: 96 });
    place(engine, 'mosaic', { x: 72, y: 72 }, { x: 144, y: 144 });
    place(engine, 'rect', { x: 200, y: 20 }, { x: 260, y: 80 });
    const operations: [string, () => void][] = [
      ['select', () => drag(engine, { x: 48, y: 48 }, { x: 48, y: 48 })],
      ['move', () => drag(engine, { x: 60, y: 60 }, { x: 77, y: 71 })],
      ['resize', () => drag(engine, { x: 113, y: 35 }, { x: 137, y: 11 })],
      ['undo the resize', () => engine.undo()],
      ['undo the move', () => engine.undo()],
      ['redo the move', () => engine.redo()],
      ['delete the first mosaic', () => engine.deleteSelected()],
      ['undo the deletion', () => engine.undo()],
      ['move the rectangle over a mosaic', () => drag(engine, { x: 200, y: 50 }, { x: 90, y: 90 })],
    ];
    const counts: number[] = [];
    for (const [name, operate] of operations) {
      const before = engine.doc;
      operate();
      expect(engine.doc === before, name).toBe(name === 'select');
      const out = await exported(engine, frame);
      const boxes = mosaicBoxes(engine.doc.shapes);
      counts.push(boxes.length);
      for (const box of boxes) expect(unchangedPixels(out, frame, box), name).toBe(0);
    }
    expect(counts).toEqual([2, 2, 2, 2, 2, 2, 1, 2, 2]);
  });

  it('a moved and undone document exports the same pixels as before', async () => {
    const frame = noiseFrame(300, 200, 6);
    const engine = selecting(frame);
    place(engine, 'mosaic', { x: 24, y: 24 }, { x: 96, y: 96 });
    const before = await exported(engine, frame);
    drag(engine, { x: 60, y: 60 }, { x: 120, y: 90 });
    const moved = await exported(engine, frame);
    engine.undo();
    const after = await exported(engine, frame);
    expect(moved.data.some((v, i) => v !== before.data[i])).toBe(true);
    expect(after.data.every((v, i) => v === before.data[i])).toBe(true);
  });

  it('keeps the mosaic covered on screen while only its outline follows the pointer', () => {
    const frame = noiseFrame(300, 200, 7);
    const engine = selecting(frame);
    const { layers, renderer, chrome } = screen(300, 200);
    renderer.setFrame(frameCanvas(frame), frame);
    place(engine, 'mosaic', { x: 24, y: 24 }, { x: 96, y: 96 });
    engine.subscribe((snapshot, doc, preview) => {
      renderer.render(doc, preview);
      chrome.render(doc, preview, snapshot.selected);
    });
    engine.pointerDown({ x: 60, y: 60 }, noMods);
    engine.pointerMove({ x: 160, y: 60 }, noMods);
    for (const layer of layers) layer.draw();
    const { context } = layers[0].getCanvas();
    const shown = context.getImageData(0, 0, 300, 200);
    expect(unchangedPixels(shown, frame, { x: 24, y: 24, width: 72, height: 72 })).toBe(0);
    const inside = { x: 140, y: 40, width: 40, height: 40 };
    expect(unchangedPixels(shown, frame, inside)).toBe(1600);
    expect(pixel(layers[1].getCanvas().context.getImageData(0, 0, 300, 200), 124, 24)).toEqual([
      255, 255, 255, 255,
    ]);
  });

  it('finds and scales text by its drawn size', () => {
    const engine = selecting(solidFrame(600, 400, [255, 255, 255]));
    engine.setTool('text');
    engine.pointerDown({ x: 200, y: 150 }, noMods);
    engine.commitText('Glintshot');
    engine.setTool('select');
    const layer = new Konva.Layer();
    const renderer = new KonvaRenderer(layer, { scale: SCALE });
    const corner = (): Pt => {
      renderer.render(engine.doc, null);
      const { x, y, width, height } = (layer.getChildren()[0] as Konva.Text).getClientRect();
      return { x: x + width, y: y + height };
    };
    const before = corner();
    drag(engine, { x: before.x - 20, y: before.y - 20 }, { x: before.x - 20, y: before.y - 20 });
    expect(engine.snapshot.selected).toBe(1);
    drag(engine, { x: 200, y: 150 }, { x: 150, y: 150 });
    expect(engine.doc.shapes[0]).not.toMatchObject({ fontPx: 36 });
    const after = corner();
    expect(after.x).toBeCloseTo(before.x, 0);
    expect(after.y).toBeCloseTo(before.y, 0);
  });

  it('drags a large mosaic on a 14.7 megapixel frame within the frame budget', () => {
    const frame = solidFrame(5120, 2880, [120, 130, 140]);
    const engine = selecting(frame);
    const { layers, renderer, chrome } = screen(1280, 720, 0.25);
    renderer.setFrame(frameCanvas(frame), frame);
    place(engine, 'mosaic', { x: 500, y: 500 }, { x: 4000, y: 2300 });
    engine.subscribe((snapshot, doc, preview) => {
      renderer.render(doc, preview);
      chrome.render(doc, preview, snapshot.selected);
      for (const layer of layers) layer.draw();
    });
    engine.pointerDown({ x: 2000, y: 1500 }, noMods);
    const moves = 60;
    const started = performance.now();
    for (let i = 1; i <= moves; i += 1) {
      engine.pointerMove({ x: 2000 + i * 10, y: 1500 + i * 5 }, noMods);
    }
    const perMove = (performance.now() - started) / moves;
    expect(perMove).toBeLessThan(FRAME_BUDGET_MS);
  });
});
