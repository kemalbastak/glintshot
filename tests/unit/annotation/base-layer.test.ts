import { describe, expect, it } from 'vitest';
import { applyCrop } from '../../../src/annotation';
import type { Box, FramePixels } from '../../../src/annotation';
import { composeBase } from '../../../src/annotation/base-layer';
import { copyRows } from '../../../src/annotation/mosaic';
import { boxOf, docOf, draft, measure } from '../../setup/shapes';

function noiseFrame(width: number, height: number, seed = 9): FramePixels {
  const data = new Uint8ClampedArray(width * height * 4);
  let s = seed;
  for (let i = 0; i < data.length; i += 1) {
    s = (s * 1103515245 + 12345) % 2147483648;
    data[i] = i % 4 === 3 ? 255 : s % 256;
  }
  return { data, width, height };
}

function same(a: Uint8ClampedArray, b: Uint8ClampedArray, width: number, box: Box): number {
  let count = 0;
  for (let y = box.y; y < box.y + box.height; y += 1) {
    for (let x = box.x; x < box.x + box.width; x += 1) {
      const i = (y * width + x) * 4;
      if (a.subarray(i, i + 4).join() === b.subarray(i, i + 4).join()) count += 1;
    }
  }
  return count;
}

const frame = noiseFrame(120, 90);
const whole = boxOf(0, 0, 120, 90);

describe('composeBase without images', () => {
  it('returns the frame pixels of the area', () => {
    const area = boxOf(7, 5, 30, 20);
    expect(composeBase(frame, docOf(), undefined, area)).toEqual(copyRows(frame, area));
  });

  it('reads a mosaic of a cropped document at the origin of its region', () => {
    const region = boxOf(40, 30, 60, 50);
    const doc = { ...docOf(draft.mosaic(boxOf(5, 5, 30, 26))), region };
    const out = composeBase(frame, doc, undefined, whole);
    expect(same(out, frame.data, 120, boxOf(45, 35, 30, 26))).toBe(0);
    expect(same(out, frame.data, 120, whole)).toBe(120 * 90 - 30 * 26);
  });

  it('keeps the blocks of a mosaic that a crop cuts, also one that starts before the region', () => {
    const uncropped = docOf(
      draft.mosaic(boxOf(20, 10, 50, 50)),
      draft.mosaic(boxOf(60, 40, 37, 31)),
    );
    const full = composeBase(frame, uncropped, undefined, whole);
    expect(same(full, frame.data, 120, boxOf(20, 10, 50, 50))).toBe(0);
    expect(same(full, frame.data, 120, boxOf(60, 40, 37, 31))).toBe(0);
    for (const crop of [
      boxOf(33, 27, 40, 30),
      boxOf(65, 45, 20, 20),
      boxOf(0, 0, 64, 44),
      boxOf(90, 60, 12, 12),
    ]) {
      const cropped = applyCrop(uncropped, crop, measure);
      expect(cropped.shapes).toHaveLength(2);
      const out = composeBase(frame, cropped, undefined, crop);
      expect(out, JSON.stringify(crop)).toEqual(copyRows({ ...whole, data: full }, crop));
    }
  });

  it('applies a mosaic that lies outside the region when the area reaches it', () => {
    const doc = { ...docOf(draft.mosaic(boxOf(-30, -20, 24, 12))), region: boxOf(40, 30, 60, 50) };
    const out = composeBase(frame, doc, undefined, whole);
    expect(same(out, frame.data, 120, boxOf(10, 10, 24, 12))).toBe(0);
  });

  it('rejects an area that is not whole pixels inside the frame', () => {
    const doc = docOf();
    for (const area of [
      boxOf(-1, 0, 4, 4),
      boxOf(0, 0, 121, 4),
      boxOf(0.5, 0, 4, 4),
      boxOf(0, 0, 0, 4),
    ]) {
      expect(() => composeBase(frame, doc, undefined, area), JSON.stringify(area)).toThrow(
        RangeError,
      );
    }
  });

  it('refuses an image without its asset instead of leaving it out', () => {
    const doc = docOf(draft.image(boxOf(0, 0, 10, 10)));
    expect(() => composeBase(frame, doc, undefined, whole)).toThrow(RangeError);
  });
});
