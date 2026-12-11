import Konva from 'konva';
import { stepNumbers, type AnnotationDoc } from './document';
import { intersect, roundBox } from './geometry';
import { assertFrame, copyRows, pixelate } from './mosaic';
import { createNode, nodeSpec } from './renderer/nodes';
import type { Box, FramePixels, Shape } from './types';

export interface ExportInput {
  frame: FramePixels;
  selection: Box;
  doc: AnnotationDoc;
  scale: number;
  retina2x: boolean;
}

export interface ExportedBitmap {
  data: Uint8Array;
  width: number;
  height: number;
}

export interface PreparedFrame extends FramePixels {
  data: Uint8ClampedArray<ArrayBuffer>;
  x: number;
  y: number;
}

function assertScale(scale: number): void {
  if (!Number.isFinite(scale) || scale <= 0) throw new RangeError(`scale ${scale}`);
}

export function outputSize(
  selection: Box,
  scale: number,
  retina2x: boolean,
): { width: number; height: number } {
  assertScale(scale);
  const { width, height } = roundBox(selection);
  if (retina2x || scale <= 1) return { width, height };
  return {
    width: Math.max(1, Math.round(width / scale)),
    height: Math.max(1, Math.round(height / scale)),
  };
}

type MosaicShape = Extract<Shape, { kind: 'mosaic' }>;

function snapToGrid(origin: number, value: number, block: number, up: boolean): number {
  const cells = (value - origin) / block;
  return origin + (up ? Math.ceil(cells) : Math.floor(cells)) * block;
}

function applyMosaic(out: PreparedFrame, frame: FramePixels, sel: Box, m: MosaicShape): void {
  const box = roundBox(m.box);
  const visible = intersect(box, sel);
  if (!visible) return;
  const x0 = Math.max(0, box.x, snapToGrid(box.x, visible.x, m.block, false));
  const y0 = Math.max(0, box.y, snapToGrid(box.y, visible.y, m.block, false));
  const x1 = Math.min(
    frame.width,
    box.x + box.width,
    snapToGrid(box.x, visible.x + visible.width, m.block, true),
  );
  const y1 = Math.min(
    frame.height,
    box.y + box.height,
    snapToGrid(box.y, visible.y + visible.height, m.block, true),
  );
  const area = { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
  const patch = copyRows(frame, area);
  pixelate(
    patch,
    area.width,
    area.height,
    { x: box.x - area.x, y: box.y - area.y, width: box.width, height: box.height },
    m.block,
  );
  const rowBytes = visible.width * 4;
  for (let y = 0; y < visible.height; y += 1) {
    const from = ((visible.y - area.y + y) * area.width + (visible.x - area.x)) * 4;
    const to = ((visible.y - sel.y + y) * out.width + (visible.x - sel.x)) * 4;
    out.data.set(patch.subarray(from, from + rowBytes), to);
  }
}

export function prepareFrame(input: ExportInput): PreparedFrame {
  const { frame, doc } = input;
  assertFrame(frame);
  assertScale(input.scale);
  const sel = intersect(roundBox(input.selection), {
    x: 0,
    y: 0,
    width: frame.width,
    height: frame.height,
  });
  if (!sel) throw new RangeError('selection does not intersect the frame');
  const out: PreparedFrame = { ...sel, data: copyRows(frame, sel) };
  for (const shape of doc.shapes) {
    if (shape.kind === 'mosaic') applyMosaic(out, frame, sel, shape);
  }
  return out;
}

function context2d(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) throw new Error('2d canvas context unavailable');
  return ctx;
}

function canvasOf(width: number, height: number): HTMLCanvasElement {
  const canvas = Konva.Util.createCanvasElement();
  canvas.width = width;
  canvas.height = height;
  return canvas;
}

function toBitmap(image: ImageData): ExportedBitmap {
  const { data, width, height } = image;
  return { data: new Uint8Array(data.buffer, data.byteOffset, data.byteLength), width, height };
}

export async function exportSelection(
  input: ExportInput,
  stageFactory: (w: number, h: number) => Konva.Stage,
): Promise<ExportedBitmap> {
  const prepared = prepareFrame(input);
  const { width, height } = prepared;
  const shapes = input.doc.shapes.filter((s) => s.kind !== 'mosaic');
  if (shapes.some((s) => s.kind === 'text' || s.kind === 'step')) await document.fonts?.ready;
  const background = canvasOf(width, height);
  context2d(background).putImageData(new ImageData(prepared.data, width, height), 0, 0);
  const stage = stageFactory(width, height);
  try {
    const layer = new Konva.Layer({ listening: false });
    layer.getCanvas().setPixelRatio(1);
    layer.add(
      new Konva.Image({
        image: background,
        width,
        height,
        listening: false,
        perfectDrawEnabled: false,
      }),
    );
    const annotations = new Konva.Group({ x: -prepared.x, y: -prepared.y, listening: false });
    const numbers = stepNumbers(input.doc);
    for (const shape of shapes) {
      annotations.add(createNode(nodeSpec(shape, numbers.get(shape.id), input.scale)));
    }
    layer.add(annotations);
    stage.add(layer);
    const composed = stage.toCanvas({ x: 0, y: 0, width, height, pixelRatio: 1 });
    const target = outputSize(prepared, input.scale, input.retina2x);
    if (target.width === width && target.height === height) {
      return toBitmap(context2d(composed).getImageData(0, 0, width, height));
    }
    const scaled = canvasOf(target.width, target.height);
    const ctx = context2d(scaled);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = 'high';
    ctx.drawImage(composed, 0, 0, width, height, 0, 0, target.width, target.height);
    return toBitmap(ctx.getImageData(0, 0, target.width, target.height));
  } finally {
    stage.destroy();
  }
}
