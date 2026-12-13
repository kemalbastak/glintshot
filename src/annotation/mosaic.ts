import { intersect, roundBox } from './geometry';
import { isHexColor } from './style';
import type { Box, FramePixels, Pt } from './types';

export interface Span {
  from: number;
  to: number;
  srcFrom: number;
  srcTo: number;
}

export interface MosaicCells {
  columns: readonly Span[];
  rows: readonly Span[];
}

export interface Size {
  width: number;
  height: number;
}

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

function widened(from: number, to: number, block: number, limit: number): Span {
  const length = Math.min(block, limit);
  const centred = from - Math.floor((length - (to - from)) / 2);
  const srcFrom = Math.min(Math.max(centred, 0), limit - length);
  return { from, to, srcFrom, srcTo: srcFrom + length };
}

export function mosaicSpans(start: number, length: number, block: number, limit: number): Span[] {
  const from = Math.max(start, 0);
  const to = Math.min(start + length, limit);
  if (to <= from) return [];
  const edges = [from];
  const firstEdge = start + (Math.floor((from - start) / block) + 1) * block;
  for (let edge = firstEdge; edge < to; edge += block) edges.push(edge);
  edges.push(to);
  const width = (i: number): number => (edges[i + 1] as number) - (edges[i] as number);
  if (edges.length > 2 && width(0) < block) edges.splice(1, 1);
  if (edges.length > 2 && width(edges.length - 2) < block) edges.splice(edges.length - 2, 1);
  if (edges.length === 2 && to - from < block) return [widened(from, to, block, limit)];
  const spans: Span[] = [];
  for (let i = 0; i + 1 < edges.length; i += 1) {
    const a = edges[i] as number;
    const b = edges[i + 1] as number;
    spans.push({ from: a, to: b, srcFrom: a, srcTo: b });
  }
  return spans;
}

function touching(spans: readonly Span[], from: number, to: number, reach: number): Span[] {
  const seen = spans.filter((s) => s.to > from && s.from < to);
  const first = seen[0] ? spans.indexOf(seen[0]) : 0;
  return seen.length > 0
    ? spans.slice(Math.max(0, first - reach), first + seen.length + reach)
    : seen;
}

export function mosaicCells(
  frame: Size,
  box: Box,
  block: number,
  within: Box,
  reach: 0 | 1 = 0,
): MosaicCells | null {
  if (!Number.isInteger(block) || block < 1) throw new RangeError(`mosaic block ${block}`);
  if (!isIntegerBox(box)) throw new RangeError('mosaic region must be integer px');
  const columns = touching(
    mosaicSpans(box.x, box.width, block, frame.width),
    within.x,
    within.x + within.width,
    reach,
  );
  const rows = touching(
    mosaicSpans(box.y, box.height, block, frame.height),
    within.y,
    within.y + within.height,
    reach,
  );
  return columns.length > 0 && rows.length > 0 ? { columns, rows } : null;
}

function sourceOf(spans: readonly Span[]): { from: number; to: number } {
  const first = spans[0] as Span;
  const last = spans.at(-1) as Span;
  return { from: Math.min(first.srcFrom, last.srcFrom), to: Math.max(first.srcTo, last.srcTo) };
}

export function cellsSource(cells: MosaicCells): Box {
  const x = sourceOf(cells.columns);
  const y = sourceOf(cells.rows);
  return { x: x.from, y: y.from, width: x.to - x.from, height: y.to - y.from };
}

function meanOf(source: FramePixels, x0: number, y0: number, x1: number, y1: number): number[] {
  const { data, width } = source;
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
  return [r, g, b, a].map((sum) => Math.round(sum / count));
}

export function fillCells(
  source: FramePixels,
  sourceAt: Pt,
  target: FramePixels,
  targetAt: Pt,
  cells: MosaicCells,
  clip: Box,
): void {
  const right = clip.x + clip.width;
  const bottom = clip.y + clip.height;
  for (const row of cells.rows) {
    const y0 = Math.max(row.from, clip.y) - targetAt.y;
    const y1 = Math.min(row.to, bottom) - targetAt.y;
    for (const column of cells.columns) {
      const x0 = Math.max(column.from, clip.x) - targetAt.x;
      const x1 = Math.min(column.to, right) - targetAt.x;
      if (x1 <= x0 || y1 <= y0) continue;
      const mean = meanOf(
        source,
        column.srcFrom - sourceAt.x,
        row.srcFrom - sourceAt.y,
        column.srcTo - sourceAt.x,
        row.srcTo - sourceAt.y,
      );
      for (let y = y0; y < y1; y += 1) {
        for (
          let i = (y * target.width + x0) * 4, end = (y * target.width + x1) * 4;
          i < end;
          i += 4
        ) {
          target.data.set(mean, i);
        }
      }
    }
  }
}

export function fillColor(target: FramePixels, targetAt: Pt, box: Box, color: string | null): void {
  if (color === null || !isHexColor(color)) throw new RangeError(`solid mosaic colour ${color}`);
  const rgb = Number.parseInt(color.slice(1), 16);
  const line = new Uint8ClampedArray(box.width * 4);
  for (let i = 0; i < line.length; i += 4)
    line.set([rgb >> 16, (rgb >> 8) & 255, rgb & 255, 255], i);
  for (let y = box.y; y < box.y + box.height; y += 1) {
    target.data.set(line, ((y - targetAt.y) * target.width + box.x - targetAt.x) * 4);
  }
}

const origin: Pt = { x: 0, y: 0 };

export function pixelate(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  region: Box,
  block: number,
): void {
  const buffer = { data, width, height };
  assertFrame(buffer);
  const whole = { x: 0, y: 0, width, height };
  const cells = mosaicCells(buffer, region, block, whole);
  if (cells) fillCells(buffer, origin, buffer, origin, cells, whole);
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
  const data = copyRows(frame, rect);
  const cells = mosaicCells(frame, roundBox(region), block, rect);
  if (cells)
    fillCells(frame, origin, { data, width: rect.width, height: rect.height }, rect, cells, rect);
  return new ImageData(data, rect.width, rect.height);
}
