import Konva from 'konva';
import type { AssetStore } from './assets';
import type { AnnotationDoc } from './document';
import { intersect, roundBox, sameBox } from './geometry';
import { assertFrame, copyRows } from './mosaic';
import { mosaicSource, paintMosaic } from './mosaic-blur';
import type { Box, FramePixels, MosaicLayer, Pt } from './types';

type MosaicPart = { kind: 'mosaic' } & MosaicLayer;
type BaseLayer = { kind: 'image'; box: Box; source: CanvasImageSource } | MosaicPart;

const frameOrigin: Pt = { x: 0, y: 0 };

type Cropped = Pick<AnnotationDoc, 'region'>;

export function regionOrigin(doc: Cropped): Pt {
  return doc.region ? { x: Math.round(doc.region.x), y: Math.round(doc.region.y) } : frameOrigin;
}

export function documentArea(frame: FramePixels, doc: Cropped): Box | null {
  const whole = { x: 0, y: 0, width: frame.width, height: frame.height };
  return doc.region ? intersect(roundBox(doc.region), whole) : whole;
}

function isMosaic(layer: BaseLayer): layer is MosaicPart {
  return layer.kind === 'mosaic';
}

function inFrame(box: Box, at: Pt): Box {
  return { ...box, x: box.x + at.x, y: box.y + at.y };
}

function baseLayers(doc: AnnotationDoc, assets: AssetStore | undefined): BaseLayer[] {
  const at = regionOrigin(doc);
  const layers: BaseLayer[] = [];
  for (const shape of doc.shapes) {
    if (shape.kind === 'mosaic') {
      const { block, mode = 'pixelate', color = null } = shape;
      layers.push({ kind: 'mosaic', box: inFrame(roundBox(shape.box), at), block, mode, color });
    }
    if (shape.kind === 'image') {
      const asset = assets?.get(shape.asset);
      if (!asset) throw new RangeError(`image asset ${shape.asset} is not in the store`);
      layers.push({ kind: 'image', box: inFrame(shape.box, at), source: asset.source });
    }
  }
  return layers;
}

function assertArea(frame: FramePixels, area: Box): void {
  const { x, y, width, height } = area;
  const fits =
    [x, y, width, height].every(Number.isInteger) &&
    x >= 0 &&
    y >= 0 &&
    width >= 1 &&
    height >= 1 &&
    x + width <= frame.width &&
    y + height <= frame.height;
  if (!fits) throw new RangeError(`area ${width}x${height} at ${x},${y} outside the frame`);
}

function union(a: Box, b: Box): Box {
  const x = Math.min(a.x, b.x);
  const y = Math.min(a.y, b.y);
  const right = Math.max(a.x + a.width, b.x + b.width);
  const bottom = Math.max(a.y + a.height, b.y + b.height);
  return { x, y, width: right - x, height: bottom - y };
}

interface Step {
  painted: Box;
  read: Box;
}

interface Plan {
  canvas: Box;
  steps: readonly (Step | null)[];
}

function planCanvas(frame: FramePixels, layers: readonly BaseLayer[], area: Box): Plan {
  const steps = new Array<Step | null>(layers.length).fill(null);
  let canvas = area;
  for (let i = layers.length - 1; i >= 0; i -= 1) {
    const layer = layers[i] as BaseLayer;
    const painted = layer.kind === 'mosaic' ? intersect(layer.box, canvas) : null;
    if (layer.kind !== 'mosaic' || !painted) continue;
    const read = mosaicSource(layer, painted, frame);
    steps[i] = { painted, read };
    canvas = union(canvas, read);
  }
  return { canvas, steps };
}

function withoutImages(
  frame: FramePixels,
  layers: readonly MosaicPart[],
  area: Box,
): Uint8ClampedArray<ArrayBuffer> {
  const firstOther = layers.findIndex((layer) => layer.mode !== 'pixelate');
  const fromFrame = firstOther < 0 ? layers : layers.slice(0, firstOther);
  const fromComposed = layers.slice(fromFrame.length);
  const { canvas, steps } = planCanvas(frame, fromComposed, area);
  const composed = { data: copyRows(frame, canvas), width: canvas.width, height: canvas.height };
  for (const layer of fromFrame) paintMosaic(layer, frame, frameOrigin, composed, canvas, canvas);
  for (const [i, layer] of fromComposed.entries()) {
    const step = steps[i];
    if (step) paintMosaic(layer, composed, canvas, composed, canvas, step.painted, frame);
  }
  if (sameBox(canvas, area)) return composed.data;
  return copyRows(composed, { ...area, x: area.x - canvas.x, y: area.y - canvas.y });
}

function context2d(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) throw new Error('2d canvas context unavailable');
  return ctx;
}

function onCanvas(
  frame: FramePixels,
  layers: readonly BaseLayer[],
  area: Box,
): Uint8ClampedArray<ArrayBuffer> {
  const firstImage = layers.findIndex((layer) => layer.kind === 'image');
  const belowImages = layers.slice(0, firstImage).filter(isMosaic);
  const fromImages = layers.slice(firstImage);
  const plan = planCanvas(frame, fromImages, area);
  const { x, y, width, height } = plan.canvas;
  const canvas = Konva.Util.createCanvasElement();
  canvas.width = width;
  canvas.height = height;
  const ctx = context2d(canvas);
  const background = withoutImages(frame, belowImages, plan.canvas);
  ctx.putImageData(new ImageData(background, width, height), 0, 0);
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = 'high';
  for (const [i, layer] of fromImages.entries()) {
    if (layer.kind === 'image') {
      const { box } = layer;
      ctx.drawImage(layer.source, box.x - x, box.y - y, box.width, box.height);
      continue;
    }
    const step = plan.steps[i];
    if (!step) continue;
    const { painted, read } = step;
    const pixels = ctx.getImageData(read.x - x, read.y - y, read.width, read.height);
    paintMosaic(layer, pixels, read, pixels, read, painted, frame);
    ctx.putImageData(
      pixels,
      read.x - x,
      read.y - y,
      painted.x - read.x,
      painted.y - read.y,
      painted.width,
      painted.height,
    );
  }
  const composed = ctx.getImageData(area.x - x, area.y - y, area.width, area.height).data;
  canvas.width = 0;
  canvas.height = 0;
  return composed;
}

export function composeBase(
  frame: FramePixels,
  doc: AnnotationDoc,
  assets: AssetStore | undefined,
  area: Box,
): Uint8ClampedArray<ArrayBuffer> {
  assertFrame(frame);
  assertArea(frame, area);
  const layers = baseLayers(doc, assets);
  return layers.some((layer) => layer.kind === 'image')
    ? onCanvas(frame, layers, area)
    : withoutImages(frame, layers.filter(isMosaic), area);
}
