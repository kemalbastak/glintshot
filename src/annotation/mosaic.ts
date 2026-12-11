import { intersect, roundBox } from './geometry';
import type { Box, FramePixels } from './types';

function isIntegerBox(b: Box): boolean {
  return [b.x, b.y, b.width, b.height].every(Number.isInteger);
}

export function assertFrame(frame: FramePixels): void {
  const { data, width, height } = frame;
  if (!Number.isInteger(width) || !Number.isInteger(height) || width < 1 || height < 1) {
    throw new RangeError(`frame size ${width}x${height}`);
  }
  if (data.length !== width * height * 4) {
    throw new RangeError(`frame buffer ${data.length} for ${width}x${height}`);
  }
}

export function pixelate(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  region: Box,
  block: number,
): void {
  assertFrame({ data, width, height });
  if (!Number.isInteger(block) || block < 1) throw new RangeError(`mosaic block ${block}`);
  if (!isIntegerBox(region)) throw new RangeError('mosaic region must be integer px');
  const clip = intersect(region, { x: 0, y: 0, width, height });
  if (!clip) return;
  const right = clip.x + clip.width;
  const bottom = clip.y + clip.height;
  const firstX = region.x + Math.floor((clip.x - region.x) / block) * block;
  const firstY = region.y + Math.floor((clip.y - region.y) / block) * block;
  for (let cy = firstY; cy < bottom; cy += block) {
    const y0 = Math.max(cy, clip.y);
    const y1 = Math.min(cy + block, bottom);
    for (let cx = firstX; cx < right; cx += block) {
      const x0 = Math.max(cx, clip.x);
      const x1 = Math.min(cx + block, right);
      fillMean(data, width, x0, y0, x1, y1);
    }
  }
}

function fillMean(
  data: Uint8ClampedArray,
  width: number,
  x0: number,
  y0: number,
  x1: number,
  y1: number,
): void {
  let r = 0;
  let g = 0;
  let b = 0;
  let a = 0;
  for (let y = y0; y < y1; y += 1) {
    for (let i = (y * width + x0) * 4, end = (y * width + x1) * 4; i < end; i += 4) {
      r += data[i] as number;
      g += data[i + 1] as number;
      b += data[i + 2] as number;
      a += data[i + 3] as number;
    }
  }
  const count = (x1 - x0) * (y1 - y0);
  const mean = [r, g, b, a].map((sum) => Math.round(sum / count));
  for (let y = y0; y < y1; y += 1) {
    for (let i = (y * width + x0) * 4, end = (y * width + x1) * 4; i < end; i += 4) {
      data.set(mean, i);
    }
  }
}

export function copyRows(frame: FramePixels, box: Box): Uint8ClampedArray<ArrayBuffer> {
  const out = new Uint8ClampedArray(box.width * box.height * 4);
  const rowBytes = box.width * 4;
  for (let y = 0; y < box.height; y += 1) {
    const from = ((box.y + y) * frame.width + box.x) * 4;
    out.set(frame.data.subarray(from, from + rowBytes), y * rowBytes);
  }
  return out;
}

export function mosaicRect(frame: FramePixels, region: Box): Box | null {
  return intersect(roundBox(region), { x: 0, y: 0, width: frame.width, height: frame.height });
}

export function mosaicPatch(frame: FramePixels, region: Box, block: number): ImageData {
  assertFrame(frame);
  const rect = mosaicRect(frame, region);
  if (!rect) throw new RangeError('mosaic region outside the frame');
  const grid = roundBox(region);
  const data = copyRows(frame, rect);
  pixelate(
    data,
    rect.width,
    rect.height,
    { x: grid.x - rect.x, y: grid.y - rect.y, width: grid.width, height: grid.height },
    block,
  );
  return new ImageData(data, rect.width, rect.height);
}
