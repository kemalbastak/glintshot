import Konva from 'konva';
import { stepNumbers, type AnnotationDoc } from './document';
import { intersect, roundBox } from './geometry';
import { assertFrame, copyRows, fillCells, mosaicCells } from './mosaic';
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

function applyMosaic(out: PreparedFrame, frame: FramePixels, sel: Box, m: MosaicShape): void {
  const box = roundBox(m.box);
  const visible = intersect(box, sel);
  const cells = visible && mosaicCells(frame, box, m.block, visible);
  if (cells) fillCells(frame, { x: 0, y: 0 }, out, sel, cells, visible);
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
