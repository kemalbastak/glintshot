import Konva from 'konva';
import type { AssetStore } from './assets';
import type { AnnotationDoc } from './document';
import { intersect, roundBox } from './geometry';
import {
  assertFrame,
  cellsExtent,
  cellsSource,
  copyRows,
  fillCells,
  mosaicCells,
  type MosaicCells,
} from './mosaic';
import type { Box, FramePixels, Pt } from './types';

type BaseLayer =
  | { kind: 'image'; box: Box; source: CanvasImageSource }
  | { kind: 'mosaic'; box: Box; block: number };

const frameOrigin: Pt = { x: 0, y: 0 };

type Cropped = Pick<AnnotationDoc, 'region'>;

export function regionOrigin(doc: Cropped): Pt {
  return doc.region ? { x: Math.round(doc.region.x), y: Math.round(doc.region.y) } : frameOrigin;
}

export function documentArea(frame: FramePixels, doc: Cropped): Box | null {
  const whole = { x: 0, y: 0, width: frame.width, height: frame.height };
  return doc.region ? intersect(roundBox(doc.region), whole) : whole;
}

function inFrame(box: Box, at: Pt): Box {
  return { ...box, x: box.x + at.x, y: box.y + at.y };
}

function baseLayers(doc: AnnotationDoc, assets: AssetStore | undefined): BaseLayer[] {
  const at = regionOrigin(doc);
  const layers: BaseLayer[] = [];
  for (const shape of doc.shapes) {
    if (shape.kind === 'mosaic') {
      layers.push({ kind: 'mosaic', box: inFrame(roundBox(shape.box), at), block: shape.block });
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

function fromFrame(
  frame: FramePixels,
  layers: readonly BaseLayer[],
  area: Box,
): Uint8ClampedArray<ArrayBuffer> {
  const out = { data: copyRows(frame, area), width: area.width, height: area.height };
  for (const layer of layers) {
    if (layer.kind !== 'mosaic') continue;
    const visible = intersect(layer.box, area);
    const cells = visible && mosaicCells(frame, layer.box, layer.block, visible);
    if (cells) fillCells(frame, frameOrigin, out, area, cells, visible);
  }
  return out.data;
}

interface Plan {
  canvas: Box;
  cells: readonly (MosaicCells | null)[];
}

function planCanvas(frame: FramePixels, layers: readonly BaseLayer[], area: Box): Plan {
  const cells = new Array<MosaicCells | null>(layers.length).fill(null);
  let canvas = area;
  for (let i = layers.length - 1; i >= 0; i -= 1) {
    const layer = layers[i] as BaseLayer;
    if (layer.kind !== 'mosaic') continue;
    const needed = mosaicCells(frame, layer.box, layer.block, canvas);
    if (!needed) continue;
    cells[i] = needed;
    canvas = union(canvas, cellsSource(needed));
  }
  return { canvas, cells };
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
  const belowImages = layers.slice(0, firstImage);
  const fromImages = layers.slice(firstImage);
  const plan = planCanvas(frame, fromImages, area);
  const { x, y, width, height } = plan.canvas;
  const canvas = Konva.Util.createCanvasElement();
  canvas.width = width;
  canvas.height = height;
  const ctx = context2d(canvas);
  const background = fromFrame(frame, belowImages, plan.canvas);
  ctx.putImageData(new ImageData(background, width, height), 0, 0);
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = 'high';
  for (const [i, layer] of fromImages.entries()) {
    if (layer.kind === 'image') {
      const { box } = layer;
      ctx.drawImage(layer.source, box.x - x, box.y - y, box.width, box.height);
      continue;
    }
    const cells = plan.cells[i];
    if (!cells) continue;
    const source = cellsSource(cells);
    const extent = cellsExtent(cells);
    const pixels = ctx.getImageData(source.x - x, source.y - y, source.width, source.height);
    fillCells(pixels, source, pixels, source, cells, extent);
    ctx.putImageData(
      pixels,
      source.x - x,
      source.y - y,
      extent.x - source.x,
      extent.y - source.y,
      extent.width,
      extent.height,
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
    : fromFrame(frame, layers, area);
}
