import { intersect } from './geometry';
import {
  cellsSource,
  fillCells,
  fillColor,
  mosaicCells,
  type MosaicCells,
  type Size,
  type Span,
} from './mosaic';
import type { Box, FramePixels, MosaicLayer, Pt } from './types';

const ONE = 256;

interface Mix {
  cell: number;
  next: number;
  weight: number;
}

export class CellMeans {
  declare private readonly brand: never;

  private constructor(
    readonly columns: readonly Span[],
    readonly rows: readonly Span[],
    readonly means: Uint8Array,
  ) {}

  static average(source: FramePixels, sourceAt: Pt, { columns, rows }: MosaicCells): CellMeans {
    const { data, width } = source;
    const stride = columns.length * 4;
    const means = new Uint8Array(rows.length * stride);
    const sums = new Float64Array(stride);
    for (const [j, row] of rows.entries()) {
      sums.fill(0);
      for (let y = row.srcFrom - sourceAt.y; y < row.srcTo - sourceAt.y; y += 1) {
        for (let c = 0; c < columns.length; c += 1) {
          const { srcFrom, srcTo } = columns[c] as Span;
          let r = 0;
          let g = 0;
          let b = 0;
          let a = 0;
          const end = (y * width + srcTo - sourceAt.x) * 4;
          for (let i = (y * width + srcFrom - sourceAt.x) * 4; i < end; i += 4) {
            r += data[i] as number;
            g += data[i + 1] as number;
            b += data[i + 2] as number;
            a += data[i + 3] as number;
          }
          const at = c * 4;
          sums[at] = (sums[at] as number) + r;
          sums[at + 1] = (sums[at + 1] as number) + g;
          sums[at + 2] = (sums[at + 2] as number) + b;
          sums[at + 3] = (sums[at + 3] as number) + a;
        }
      }
      for (let i = 0; i < stride; i += 1) {
        const { srcFrom, srcTo } = columns[i >> 2] as Span;
        const count = (srcTo - srcFrom) * (row.srcTo - row.srcFrom);
        means[j * stride + i] = Math.round((sums[i] as number) / count);
      }
    }
    return new CellMeans(columns, rows, means);
  }
}

function mixes(spans: readonly Span[], from: number, length: number): Mix[] {
  const centres = spans.map((span) => span.from + span.to);
  const last = spans.length - 1;
  let cell = 0;
  return Array.from({ length }, (_, i) => {
    const at = 2 * (from + i) + 1;
    while (cell < last && (centres[cell + 1] as number) <= at) cell += 1;
    const centre = centres[cell] as number;
    if (cell === last || at < centre) return { cell, next: cell, weight: 0 };
    const gap = (centres[cell + 1] as number) - centre;
    const weight = Math.floor((2 * ONE * (at - centre) + gap) / (2 * gap));
    return { cell, next: cell + 1, weight };
  });
}

export function smooth(cells: CellMeans, clip: Box): Uint8ClampedArray<ArrayBuffer> {
  const { means, columns, rows } = cells;
  const { width, height } = clip;
  const stride = width * 4;
  const out = new Uint8ClampedArray(stride * height);
  const across = mixes(columns, clip.x, width);
  const blended = (row: number): Int32Array => {
    const line = new Int32Array(stride);
    const start = row * columns.length * 4;
    for (let x = 0; x < width; x += 1) {
      const { cell, next, weight } = across[x] as Mix;
      const a = start + cell * 4;
      const b = start + next * 4;
      for (let channel = 0; channel < 4; channel += 1) {
        line[x * 4 + channel] =
          (means[a + channel] as number) * (ONE - weight) + (means[b + channel] as number) * weight;
      }
    }
    return line;
  };
  let cell = -1;
  let upper: Int32Array = new Int32Array(0);
  let lower = upper;
  for (const [y, mix] of mixes(rows, clip.y, height).entries()) {
    if (mix.cell !== cell) {
      upper = mix.cell === cell + 1 && cell >= 0 ? lower : blended(mix.cell);
      lower = mix.cell + 1 < rows.length ? blended(mix.cell + 1) : upper;
      cell = mix.cell;
    }
    const { weight } = mix;
    const start = y * stride;
    for (let i = 0; i < stride; i += 1) {
      out[start + i] =
        ((upper[i] as number) * (ONE - weight) + (lower[i] as number) * weight + 32_768) >> 16;
    }
  }
  return out;
}

function paintBlur(
  source: FramePixels,
  sourceAt: Pt,
  target: FramePixels,
  targetAt: Pt,
  cells: MosaicCells,
  clip: Box,
): void {
  const pixels = smooth(CellMeans.average(source, sourceAt, cells), clip);
  const stride = clip.width * 4;
  for (let y = 0; y < clip.height; y += 1) {
    const at = ((clip.y + y - targetAt.y) * target.width + clip.x - targetAt.x) * 4;
    target.data.set(pixels.subarray(y * stride, (y + 1) * stride), at);
  }
}

function cellsFor(
  { box, block, mode }: MosaicLayer,
  painted: Box,
  frame: Size,
): MosaicCells | null {
  if (mode === 'solid') return null;
  return mosaicCells(frame, box, block, painted, mode === 'blur' ? 1 : 0);
}

export function mosaicSource(layer: MosaicLayer, painted: Box, frame: Size): Box {
  const cells = cellsFor(layer, painted, frame);
  return cells ? cellsSource(cells) : painted;
}

export function paintMosaic(
  layer: MosaicLayer,
  source: FramePixels,
  sourceAt: Pt,
  target: FramePixels,
  targetAt: Pt,
  clip: Box,
  frame: Size = source,
): void {
  const inFrame = intersect(layer.box, { x: 0, y: 0, width: frame.width, height: frame.height });
  const painted = inFrame && intersect(inFrame, clip);
  if (!painted) return;
  const cells = cellsFor(layer, painted, frame);
  if (!cells) fillColor(target, targetAt, painted, layer.color);
  else if (layer.mode === 'blur') paintBlur(source, sourceAt, target, targetAt, cells, painted);
  else fillCells(source, sourceAt, target, targetAt, cells, painted);
}
