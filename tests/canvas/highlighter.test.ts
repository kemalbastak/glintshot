import Konva from 'konva';
import { describe, expect, it } from 'vitest';
import { KonvaRenderer, addShape, emptyDoc, exportSelection } from '../../src/annotation';
import type { AnnotationDoc, FramePixels } from '../../src/annotation';
import { frameCanvas, noiseFrame, pixel, solidFrame, stageFactory } from '../setup/canvas';

const gold = [242, 181, 68];

function highlighterDoc(): AnnotationDoc {
  return addShape(emptyDoc, {
    kind: 'highlighter',
    points: [10, 30, 90, 30],
    color: '#F2B544',
    strokeWidth: 16,
  });
}

function multiply(backdrop: number, colour: number): number {
  return backdrop * (1 - 0.45) + 0.45 * ((backdrop * colour) / 255);
}

async function exportOf(frame: FramePixels, doc: AnnotationDoc) {
  return exportSelection(
    {
      frame,
      selection: { x: 0, y: 0, width: frame.width, height: frame.height },
      doc,
      scale: 2,
      retina2x: true,
    },
    stageFactory,
  );
}

describe('highlighter', () => {
  it('blends multiply at alpha 0.45 on a white backdrop within ±2', async () => {
    const out = await exportOf(solidFrame(100, 60, [255, 255, 255]), highlighterDoc());
    const got = pixel(out, 50, 30);
    gold.forEach((c, i) =>
      expect(Math.abs((got[i] as number) - multiply(255, c))).toBeLessThanOrEqual(2),
    );
    expect(got[3]).toBe(255);
    expect(pixel(out, 50, 5)).toEqual([255, 255, 255, 255]);
  });

  it('darkens a grey backdrop like multiply, not like normal alpha', async () => {
    const out = await exportOf(solidFrame(100, 60, [128, 128, 128]), highlighterDoc());
    const got = pixel(out, 50, 30);
    gold.forEach((c, i) =>
      expect(Math.abs((got[i] as number) - multiply(128, c))).toBeLessThanOrEqual(2),
    );
  });

  it('the live single content layer matches the export (DEV-15, DEV-7)', async () => {
    const frame = noiseFrame(100, 60, 5);
    let doc = addShape(emptyDoc, {
      kind: 'rect',
      box: { x: 20, y: 10, width: 30, height: 30 },
      color: '#FF5A5F',
      strokeWidth: 4,
    });
    doc = addShape(doc, { kind: 'mosaic', box: { x: 10, y: 5, width: 60, height: 40 }, block: 8 });
    doc = addShape(doc, {
      kind: 'highlighter',
      points: [5, 30, 95, 30],
      color: '#F2B544',
      strokeWidth: 16,
    });
    doc = addShape(doc, { kind: 'step', center: { x: 80, y: 15 }, color: '#4C9AFF', radius: 10 });
    const stage = stageFactory(100, 60);
    const layer = new Konva.Layer();
    stage.add(layer);
    const renderer = new KonvaRenderer(layer, { scale: 2 });
    renderer.setFrame(frameCanvas(frame), frame);
    renderer.render(doc, null);
    expect(stage.getLayers()).toHaveLength(1);
    const kinds = layer.getChildren().map((n) => n.getClassName());
    expect(kinds).toEqual(['Image', 'Image', 'Rect', 'Line', 'Group']);
    const live = layer.toCanvas({ x: 0, y: 0, width: 100, height: 60, pixelRatio: 1 });
    const liveData = live.getContext('2d')?.getImageData(0, 0, 100, 60);
    const out = await exportOf(frame, doc);
    let maxDelta = 0;
    for (let i = 0; i < out.data.length; i += 1) {
      maxDelta = Math.max(
        maxDelta,
        Math.abs((out.data[i] as number) - (liveData?.data[i] ?? -999)),
      );
    }
    expect(maxDelta).toBeLessThanOrEqual(2);
    expect(pixel(out, 21, 15)).toEqual([255, 90, 95, 255]);
    renderer.destroy();
    expect(layer.getChildren()).toHaveLength(0);
  });

  it('the renderer diffs by id, keeps unchanged nodes and shows the preview on top', () => {
    const frame = solidFrame(50, 50, [255, 255, 255]);
    const stage = stageFactory(50, 50);
    const layer = new Konva.Layer();
    stage.add(layer);
    const renderer = new KonvaRenderer(layer, { scale: 1 });
    const doc1 = addShape(emptyDoc, {
      kind: 'line',
      a: { x: 0, y: 0 },
      b: { x: 10, y: 10 },
      color: '#111214',
      strokeWidth: 2,
    });
    renderer.render(doc1, null);
    renderer.setFrame(frameCanvas(frame), frame);
    renderer.render(doc1, null);
    const lineNode = layer.getChildren()[1];
    const doc2 = addShape(doc1, {
      kind: 'mosaic',
      box: { x: 5, y: 5, width: 20, height: 20 },
      block: 4,
    });
    renderer.render(doc2, { kind: 'mosaic', box: { x: 1, y: 1, width: 5, height: 5 }, block: 4 });
    const children = layer.getChildren();
    expect(children.map((n) => n.getClassName())).toEqual(['Image', 'Image', 'Line', 'Rect']);
    expect(children[2]).toBe(lineNode);
    renderer.render(doc1, null);
    expect(layer.getChildren().map((n) => n.getClassName())).toEqual(['Image', 'Line']);
    renderer.render(
      {
        ...doc1,
        shapes: [{ id: 9, kind: 'mosaic', box: { x: 90, y: 90, width: 5, height: 5 }, block: 4 }],
      },
      null,
    );
    expect(layer.getChildren().map((n) => n.getClassName())).toEqual(['Image']);
    expect(() => new KonvaRenderer(layer, { scale: 0 })).toThrow(RangeError);
  });
});
