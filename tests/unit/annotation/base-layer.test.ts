import { describe, expect, it } from 'vitest';
import { applyCrop } from '../../../src/annotation';
import type { Box, FramePixels, MosaicMode, ShapeDraft } from '../../../src/annotation';
import { composeBase } from '../../../src/annotation/base-layer';
import { copyRows } from '../../../src/annotation/mosaic';
import { paintMosaic } from '../../../src/annotation/mosaic-blur';
import { pixel, randomIn } from '../../setup/pixels';
import { MODES } from '../../setup/redaction';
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
const palette = ['#FF5A5F', '#4C9AFF', '#111214'];

function randomMosaic(random: (limit: number) => number): ShapeDraft {
  const box = boxOf(random(140) - 20, random(110) - 20, 1 + random(80), 1 + random(60));
  const mode = MODES[random(3)] as MosaicMode;
  return { ...draft.mosaic(box, mode, palette[random(3)]), block: 2 + random(20) };
}

function randomStacks(count: number, seed: number): ShapeDraft[][] {
  const random = randomIn(seed);
  return Array.from({ length: count }, () =>
    Array.from({ length: 1 + random(5) }, () => randomMosaic(random)),
  );
}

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

  it.each(MODES)('keeps the pixels of a %s mosaic that a crop cuts', (mode) => {
    const uncropped = docOf(
      draft.mosaic(boxOf(20, 10, 50, 50), mode),
      draft.mosaic(boxOf(60, 40, 37, 31), mode),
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

describe('a stack of mosaics', () => {
  const composed = (stack: readonly ShapeDraft[], source = frame): Uint8ClampedArray =>
    composeBase(source, docOf(...stack), undefined, whole);

  it('paints a shape without a mode as Pixelate', () => {
    const box = boxOf(20, 10, 50, 50);
    const old = composed([draft.mosaic(box)]);
    expect(old).toEqual(composed([draft.mosaic(box, 'pixelate')]));
    expect(old).not.toEqual(composed([draft.mosaic(box, 'blur')]));
  });

  it('reads the frame while every earlier layer is Pixelate and the composed picture after that', () => {
    const origin = { x: 0, y: 0 };
    for (const stack of randomStacks(60, 3)) {
      const expected = { ...frame, data: frame.data.slice() };
      let isPlain = true;
      for (const shape of stack) {
        if (shape.kind !== 'mosaic') continue;
        const { box, block, mode = 'pixelate', color = null } = shape;
        isPlain &&= mode === 'pixelate';
        const source = isPlain ? frame : { ...expected, data: expected.data.slice() };
        paintMosaic({ box, block, mode, color }, source, origin, expected, origin, whole);
      }
      expect(composed(stack), JSON.stringify(stack)).toEqual(expected.data);
    }
  });

  it('keeps what a layer painted, whatever layers follow it elsewhere', () => {
    for (const stack of randomStacks(60, 4)) {
      const full = { ...whole, data: composed(stack) };
      for (let k = 1; k < stack.length; k += 1) {
        const early = { ...whole, data: composed(stack.slice(0, k)) };
        const later = stack.slice(k).flatMap((s) => (s.kind === 'mosaic' ? [s.box] : []));
        const changed: string[] = [];
        for (let y = 0; y < 90; y += 1) {
          for (let x = 0; x < 120; x += 1) {
            const isCovered = later.some(
              (b) => x >= b.x && x < b.x + b.width && y >= b.y && y < b.y + b.height,
            );
            if (!isCovered && pixel(full, x, y).join() !== pixel(early, x, y).join()) {
              changed.push(`${x},${y}`);
            }
          }
        }
        expect(changed, `${k} of ${JSON.stringify(stack)}`).toEqual([]);
      }
    }
  });

  it('gives any part of the picture the pixels of the whole one', () => {
    const random = randomIn(12);
    for (const stack of randomStacks(60, 5)) {
      const full = { ...whole, data: composed(stack) };
      for (let cut = 0; cut < 5; cut += 1) {
        const [x, y] = [random(120), random(90)];
        const area = boxOf(x, y, 1 + random(120 - x), 1 + random(90 - y));
        const part = composeBase(frame, docOf(...stack), undefined, area);
        expect(part, JSON.stringify({ area, stack })).toEqual(copyRows(full, area));
      }
    }
  });

  it('never brings back what a Solid below it hides', () => {
    const hidden = boxOf(25, 20, 60, 45);
    const other = { ...frame, data: frame.data.slice() };
    for (let y = hidden.y; y < hidden.y + hidden.height; y += 1) {
      other.data.fill(0, (y * 120 + hidden.x) * 4, (y * 120 + hidden.x + hidden.width) * 4);
    }
    for (const stack of randomStacks(40, 6)) {
      const covered = [draft.mosaic(hidden, 'solid'), ...stack];
      expect(composed(covered, other), JSON.stringify(stack)).toEqual(composed(covered));
    }
  });
});
