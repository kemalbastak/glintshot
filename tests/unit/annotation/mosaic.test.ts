import { describe, expect, it } from 'vitest';
import { mosaicPatch, mosaicRect, mosaicSpans, pixelate } from '../../../src/annotation/mosaic';
import type { Box } from '../../../src/annotation/types';

function noise(width: number, height: number, seed = 7): Uint8ClampedArray {
  const data = new Uint8ClampedArray(width * height * 4);
  let s = seed;
  for (let i = 0; i < data.length; i += 1) {
    s = (s * 1103515245 + 12345) % 2147483648;
    data[i] = i % 4 === 3 ? 255 : s % 256;
  }
  return data;
}

function px(data: Uint8ClampedArray, width: number, x: number, y: number): number[] {
  const i = (y * width + x) * 4;
  return [...data.subarray(i, i + 4)];
}

function cellsUniform(
  data: Uint8ClampedArray,
  width: number,
  region: Box,
  clip: Box,
  block: number,
): boolean {
  for (let y = clip.y; y < clip.y + clip.height; y += 1) {
    for (let x = clip.x; x < clip.x + clip.width; x += 1) {
      const cx = region.x + Math.floor((x - region.x) / block) * block;
      const cy = region.y + Math.floor((y - region.y) / block) * block;
      const ax = Math.max(cx, clip.x);
      const ay = Math.max(cy, clip.y);
      if (px(data, width, x, y).join() !== px(data, width, ax, ay).join()) return false;
    }
  }
  return true;
}

function survivors(data: Uint8ClampedArray, source: Uint8ClampedArray, width: number, box: Box) {
  const same: string[] = [];
  for (let y = box.y; y < box.y + box.height; y += 1) {
    for (let x = box.x; x < box.x + box.width; x += 1) {
      if (px(data, width, x, y).join() === px(source, width, x, y).join()) same.push(`${x},${y}`);
    }
  }
  return same;
}

describe('mosaicSpans', () => {
  it('joins a remainder to the block next to it instead of leaving a thin one', () => {
    expect(mosaicSpans(10, 25, 12, 100)).toEqual([
      { from: 10, to: 22, srcFrom: 10, srcTo: 22 },
      { from: 22, to: 35, srcFrom: 22, srcTo: 35 },
    ]);
    expect(mosaicSpans(10, 24, 12, 100).map((s) => s.to - s.from)).toEqual([12, 12]);
    expect(mosaicSpans(10, 35, 12, 100).map((s) => s.to - s.from)).toEqual([12, 23]);
  });

  it('joins a block that the frame edge cuts at the start', () => {
    const cut = (start: number, length: number) =>
      mosaicSpans(start, length, 12, 100).map((s) => [s.from, s.to]);
    expect(cut(-11, 40)).toEqual([
      [0, 13],
      [13, 29],
    ]);
    expect(cut(-11, 30)).toEqual([[0, 19]]);
    expect(cut(75, 40)).toEqual([
      [75, 87],
      [87, 100],
    ]);
  });

  it('mixes a full block around a region that is narrower than one, inside the frame', () => {
    expect(mosaicSpans(50, 1, 12, 100)).toEqual([{ from: 50, to: 51, srcFrom: 45, srcTo: 57 }]);
    expect(mosaicSpans(0, 3, 12, 100)).toEqual([{ from: 0, to: 3, srcFrom: 0, srcTo: 12 }]);
    expect(mosaicSpans(98, 2, 12, 100)).toEqual([{ from: 98, to: 100, srcFrom: 88, srcTo: 100 }]);
    expect(mosaicSpans(95, 30, 12, 100)).toEqual([{ from: 95, to: 100, srcFrom: 88, srcTo: 100 }]);
    expect(mosaicSpans(2, 3, 12, 8)).toEqual([{ from: 2, to: 5, srcFrom: 0, srcTo: 8 }]);
  });

  it('covers the clipped region once, with every block mixing a full block where the frame has one', () => {
    for (let block = 1; block <= 9; block += 1) {
      for (let limit = 1; limit <= 30; limit += 7) {
        for (let start = -12; start <= 30; start += 1) {
          for (let length = 1; length <= 30; length += 1) {
            const spans = mosaicSpans(start, length, block, limit);
            const from = Math.max(start, 0);
            const to = Math.min(start + length, limit);
            const name = `${start}+${length} block ${block} limit ${limit}`;
            if (to <= from) {
              expect(spans, name).toEqual([]);
              continue;
            }
            expect(spans[0]?.from, name).toBe(from);
            expect(spans.at(-1)?.to, name).toBe(to);
            for (const [i, s] of spans.entries()) {
              if (i > 0) expect(s.from, name).toBe(spans[i - 1]?.to);
              expect(s.srcTo - s.srcFrom, name).toBeGreaterThanOrEqual(Math.min(block, limit));
              expect(s.srcFrom <= s.from && s.to <= s.srcTo, name).toBe(true);
              expect(s.srcFrom >= 0 && s.srcTo <= limit, name).toBe(true);
              expect(s.to - s.from, name).toBeLessThan(3 * block);
            }
          }
        }
      }
    }
  });

  it('has no span for a region outside the frame', () => {
    expect(mosaicSpans(100, 5, 4, 100)).toEqual([]);
    expect(mosaicSpans(-5, 5, 4, 100)).toEqual([]);
  });
});

describe('pixelate', () => {
  it('leaves no source pixel at a size of whole blocks plus one', () => {
    const width = 60;
    const source = noise(width, 50);
    for (const block of [4, 12]) {
      for (const extra of [1, 2, block - 1]) {
        const region = { x: 5, y: 4, width: 2 * block + extra, height: block + extra };
        const data = source.slice();
        pixelate(data, width, 50, region, block);
        expect(survivors(data, source, width, region), `${block}+${extra}`).toEqual([]);
      }
    }
  });

  it('leaves no source pixel in a region smaller than a block', () => {
    const width = 60;
    const source = noise(width, 50);
    const regions = [
      { x: 30, y: 20, width: 1, height: 1 },
      { x: 0, y: 0, width: 1, height: 1 },
      { x: 59, y: 49, width: 1, height: 1 },
      { x: 7, y: 3, width: 3, height: 40 },
      { x: 7, y: 3, width: 40, height: 2 },
    ];
    for (const region of regions) {
      const data = source.slice();
      pixelate(data, width, 50, region, 12);
      expect(survivors(data, source, width, region), JSON.stringify(region)).toEqual([]);
      const outside = survivors(data, source, width, { x: 0, y: 0, width, height: 50 });
      expect(outside).toHaveLength(width * 50 - region.width * region.height);
    }
  });

  it('leaves no source pixel where the frame corner cuts a block down to one pixel', () => {
    const width = 60;
    const source = noise(width, 50);
    const data = source.slice();
    pixelate(data, width, 50, { x: -11, y: -11, width: 36, height: 36 }, 12);
    expect(survivors(data, source, width, { x: 0, y: 0, width: 25, height: 25 })).toEqual([]);
    const far = source.slice();
    pixelate(far, width, 50, { x: 47, y: 37, width: 36, height: 36 }, 12);
    expect(survivors(far, source, width, { x: 47, y: 37, width: 13, height: 13 })).toEqual([]);
  });

  it('pixelate-block-uniform', () => {
    const width = 40;
    const height = 30;
    const source = noise(width, height);
    const data = source.slice();
    const region = { x: 5, y: 4, width: 23, height: 17 };
    pixelate(data, width, height, region, 6);
    expect(cellsUniform(data, width, region, region, 6)).toBe(true);
    const distinct = new Set<string>();
    for (let y = region.y; y < region.y + region.height; y += 1) {
      for (let x = region.x; x < region.x + region.width; x += 1) {
        distinct.add(px(data, width, x, y).join());
      }
    }
    expect(distinct.size).toBeLessThanOrEqual(Math.ceil(23 / 6) * Math.ceil(17 / 6));
    for (let y = 0; y < height; y += 1) {
      for (let x = 0; x < width; x += 1) {
        const inside =
          x >= region.x &&
          x < region.x + region.width &&
          y >= region.y &&
          y < region.y + region.height;
        if (!inside) expect(px(data, width, x, y)).toEqual(px(source, width, x, y));
      }
    }
  });

  it('fills each cell with the rounded channel mean', () => {
    const data = new Uint8ClampedArray([
      0, 10, 20, 255, 1, 11, 21, 255, 3, 13, 24, 255, 255, 0, 0, 255,
    ]);
    pixelate(data, 4, 1, { x: 0, y: 0, width: 3, height: 1 }, 3);
    expect([...data]).toEqual([1, 11, 22, 255, 1, 11, 22, 255, 1, 11, 22, 255, 255, 0, 0, 255]);
  });

  it('anchors the grid at the region origin even outside the buffer', () => {
    const width = 20;
    const data = noise(width, 10);
    const region = { x: -4, y: -3, width: 18, height: 12 };
    pixelate(data, width, 10, region, 5);
    const clip = { x: 0, y: 0, width: 14, height: 9 };
    expect(cellsUniform(data, width, region, clip, 5)).toBe(true);
    expect(px(data, width, 5, 0)).toEqual(px(data, width, 0, 8));
    expect(px(data, width, 5, 0)).not.toEqual(px(data, width, 6, 0));
    expect(px(data, width, 6, 0)).toEqual(px(data, width, 13, 8));
  });

  it('leaves the buffer untouched when the region misses it', () => {
    const data = noise(4, 4);
    const copy = data.slice();
    pixelate(data, 4, 4, { x: 10, y: 10, width: 4, height: 4 }, 2);
    expect(data).toEqual(copy);
  });

  it('rejects bad sizes and non-integer geometry', () => {
    const data = noise(4, 4);
    const region = { x: 0, y: 0, width: 4, height: 4 };
    expect(() => pixelate(data, 5, 4, region, 2)).toThrow(RangeError);
    expect(() => pixelate(data, 4, 4, region, 0)).toThrow(RangeError);
    expect(() => pixelate(data, 4, 4, region, 1.5)).toThrow(RangeError);
    expect(() => pixelate(data, 4, 4, { ...region, x: 0.5 }, 2)).toThrow(RangeError);
  });
});

describe('mosaicPatch', () => {
  it('returns the pixelated frame pixels of the region clipped to the frame', () => {
    const frame = { data: noise(30, 20), width: 30, height: 20 };
    const region = { x: 20, y: -5, width: 15, height: 15 };
    expect(mosaicRect(frame, region)).toEqual({ x: 20, y: 0, width: 10, height: 10 });
    const patch = mosaicPatch(frame, region, 4);
    expect([patch.width, patch.height]).toEqual([10, 10]);
    const expected = frame.data.slice();
    pixelate(expected, 30, 20, region, 4);
    for (let y = 0; y < 10; y += 1) {
      for (let x = 0; x < 10; x += 1) {
        expect(px(patch.data, 10, x, y)).toEqual(px(expected, 30, 20 + x, y));
      }
    }
  });

  it('has no patch for a region outside the frame', () => {
    const frame = { data: noise(4, 4), width: 4, height: 4 };
    const region = { x: 9, y: 9, width: 3, height: 3 };
    expect(mosaicRect(frame, region)).toBeNull();
    expect(() => mosaicPatch(frame, region, 2)).toThrow(RangeError);
  });
});
