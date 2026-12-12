import Konva from 'konva';
import type { AssetStore } from './assets';
import { composeBase, documentArea, regionOrigin } from './base-layer';
import { isBaseShape, stepNumbers, type AnnotationDoc } from './document';
import { intersect, roundBox } from './geometry';
import { assertFrame } from './mosaic';
import { createNode, nodeSpec } from './renderer/nodes';
import type { Box, FramePixels } from './types';

export interface ExportInput {
  frame: FramePixels;
  selection: Box;
  doc: AnnotationDoc;
  scale: number;
  retina2x: boolean;
  assets?: AssetStore;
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

export function prepareFrame(input: ExportInput): PreparedFrame {
  const { frame, doc } = input;
  assertFrame(frame);
  assertScale(input.scale);
  const shown = documentArea(frame, doc);
  const sel = shown && intersect(roundBox(input.selection), shown);
  if (!sel) throw new RangeError('selection does not intersect the frame');
  return { ...sel, data: composeBase(frame, doc, input.assets, sel) };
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
  const shapes = input.doc.shapes.filter((s) => !isBaseShape(s));
  const origin = regionOrigin(input.doc);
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
    const annotations = new Konva.Group({
      x: origin.x - prepared.x,
      y: origin.y - prepared.y,
      listening: false,
    });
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
