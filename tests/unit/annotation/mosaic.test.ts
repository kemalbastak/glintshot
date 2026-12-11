import { describe, expect, it } from 'vitest';
import { mosaicPatch, mosaicRect, pixelate } from '../../../src/annotation/mosaic';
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

describe('pixelate', () => {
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
    expect(px(data, width, 0, 0)).toEqual(px(data, width, 0, 1));
    expect(px(data, width, 0, 1)).not.toEqual(px(data, width, 0, 2));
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
