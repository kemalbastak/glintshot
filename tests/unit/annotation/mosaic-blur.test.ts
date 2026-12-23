import { describe, expect, expectTypeOf, it } from 'vitest';
import { composeBase } from '../../../src/annotation/base-layer';
import { intersect } from '../../../src/annotation/geometry';
import { copyRows, mosaicCells, mosaicSpans, type Span } from '../../../src/annotation/mosaic';
import { CellMeans, paintMosaic, smooth } from '../../../src/annotation/mosaic-blur';
import { mosaicBlock } from '../../../src/annotation/style';
import type { Box, FramePixels, MosaicMode } from '../../../src/annotation/types';
import { pixel, randomFrame, randomIn } from '../../setup/pixels';
import { MODES, shuffledInCells } from '../../setup/redaction';
import { boxOf, docOf, draft } from '../../setup/shapes';

const origin = { x: 0, y: 0 };
const wholeOf = ({ width, height }: FramePixels): Box => boxOf(0, 0, width, height);
const bytesIn = (frame: FramePixels, box: Box): Buffer => {
  const rows = copyRows(frame, box);
  return Buffer.from(rows.buffer, rows.byteOffset, rows.byteLength);
};

function mosaicked(frame: FramePixels, box: Box, block: number, mode: MosaicMode): FramePixels {
  const doc = docOf({ ...draft.mosaic(box, mode), block });
  return { ...frame, data: composeBase(frame, doc, undefined, wholeOf(frame)) };
}

function averaged(frame: FramePixels, box: Box, block: number): CellMeans {
  const cells = mosaicCells(frame, box, block, wholeOf(frame));
  if (!cells) throw new Error('the box is not in the frame');
  return CellMeans.average(frame, origin, cells);
}

function weightOf(spans: readonly Span[], at: number): [cell: number, weight: number] {
  const centre = ({ from, to }: Span): number => (from + to) / 2;
  const before = spans.filter((span) => centre(span) <= at + 0.5).length - 1;
  const [a, b] = [spans[before], spans[before + 1]];
  if (!a || !b) return [Math.max(before, 0), 0];
  return [before, Math.round((256 * (at + 0.5 - centre(a))) / (centre(b) - centre(a)))];
}

describe('Blur', () => {
  it('gives the same bytes for two frames whose cells have the same means', () => {
    const random = randomIn(71);
    const box = boxOf(9, 7, 101, 83);
    for (let intensity = 1; intensity <= 10; intensity += 1) {
      const block = mosaicBlock(intensity, 1);
      for (let run = 0; run < 50; run += 1) {
        const frame = randomFrame(120, 100, random, random(2) === 0);
        const other = shuffledInCells(frame, box, block, random);
        expect(bytesIn(other, box).equals(bytesIn(frame, box))).toBe(false);
        const blurred = bytesIn(mosaicked(frame, box, block, 'blur'), box);
        expect(bytesIn(mosaicked(other, box, block, 'blur'), box).equals(blurred)).toBe(true);
      }
    }
  });

  it('is the smoothed picture of what Pixelate shows', () => {
    const random = randomIn(5);
    for (const box of [boxOf(9, 7, 101, 83), boxOf(-13, 61, 60, 60), boxOf(40, 40, 60, 7)]) {
      for (const block of [10, 13, 24]) {
        const frame = randomFrame(120, 100, random);
        const seen = intersect(box, wholeOf(frame)) as Box;
        const blurred = copyRows(mosaicked(frame, box, block, 'blur'), seen);
        expect(smooth(averaged(frame, box, block), seen)).toEqual(blurred);
        if (box.height < block) continue;
        const pixelated = mosaicked(frame, box, block, 'pixelate');
        expect(smooth(averaged(pixelated, box, block), seen)).toEqual(blurred);
      }
    }
  });

  it('reads every value under the mosaic once, to average it, and no other', () => {
    const frame = randomFrame(60, 50, randomIn(8));
    const box = boxOf(11, 8, 37, 29);
    const reads = new Map<number, number>();
    const data = new Proxy(frame.data, {
      get(target, key) {
        const index = typeof key === 'string' ? Number(key) : Number.NaN;
        if (Number.isInteger(index)) reads.set(index, (reads.get(index) ?? 0) + 1);
        return Reflect.get(target, key) as unknown;
      },
    });
    const layer = { box, block: 12, mode: 'blur', color: null } as const;
    const target = { ...frame, data: frame.data.slice() };
    paintMosaic(layer, { ...frame, data }, origin, target, origin, wholeOf(frame));
    expect(reads.size).toBe(37 * 29 * 4);
    expect([...reads.values()].every((count) => count === 1)).toBe(true);
    const outside = [...reads.keys()].filter((index) => {
      const [x, y] = [Math.floor(index / 4) % 60, Math.floor(index / 240)];
      return x < 11 || x >= 48 || y < 8 || y >= 37;
    });
    expect(outside).toEqual([]);
  });

  it('mixes the means of at most four cells around a pixel, rounded once', () => {
    const random = randomIn(13);
    for (const [box, block] of [
      [boxOf(6, 5, 100, 80), 16],
      [boxOf(-9, -4, 70, 61), 13],
      [boxOf(3, 90, 110, 30), 27],
    ] as const) {
      const frame = randomFrame(120, 100, random, true);
      const out = mosaicked(frame, box, block, 'blur');
      const columns = mosaicSpans(box.x, box.width, block, 120);
      const rows = mosaicSpans(box.y, box.height, block, 100);
      const means = rows.map((row) =>
        columns.map((column) => {
          const values = copyRows(
            frame,
            boxOf(
              column.srcFrom,
              row.srcFrom,
              column.srcTo - column.srcFrom,
              row.srcTo - row.srcFrom,
            ),
          );
          return [0, 1, 2, 3].map((channel) => {
            const own = [...values].filter((_, i) => i % 4 === channel);
            return Math.round(own.reduce((sum, value) => sum + value, 0) / own.length);
          });
        }),
      );
      const seen = intersect(box, wholeOf(frame)) as Box;
      const wrong: string[] = [];
      for (let y = seen.y; y < seen.y + seen.height; y += 1) {
        const [j, wy] = weightOf(rows, y);
        for (let x = seen.x; x < seen.x + seen.width; x += 1) {
          const [i, wx] = weightOf(columns, x);
          const mean = (row: number, column: number, channel: number): number =>
            means[row]?.[column]?.[channel] ?? 0;
          const expected = [0, 1, 2, 3].map((channel) => {
            const [a, b] = [mean(j, i, channel), mean(j, i + 1, channel)];
            const [c, d] = [mean(j + 1, i, channel), mean(j + 1, i + 1, channel)];
            const [top, bottom] = [a * (256 - wx) + b * wx, c * (256 - wx) + d * wx];
            return Math.round((top * (256 - wy) + bottom * wy) / 65_536);
          });
          if (pixel(out, x, y).join() !== expected.join()) wrong.push(`${x},${y}`);
        }
      }
      expect(wrong).toEqual([]);
    }
  });

  it('turns a step between two cells into a ramp between their centres', () => {
    const data = new Uint8ClampedArray(8 * 4 * 4).map((_, i) =>
      i % 4 === 3 || i % 32 >= 16 ? 255 : 0,
    );
    const out = mosaicked({ data, width: 8, height: 4 }, boxOf(0, 0, 8, 4), 4, 'blur');
    const reds = Array.from({ length: 8 }, (_, x) => pixel(out, x, 1)[0]);
    expect(reds).toEqual([0, 0, 32, 96, 159, 223, 255, 255]);
  });

  it('keeps every value where four means are equal, so an opaque region stays opaque', () => {
    const box = boxOf(3, 2, 33, 31);
    for (let value = 0; value < 256; value += 1) {
      const data = new Uint8ClampedArray(40 * 36 * 4).fill(value);
      const out = mosaicked({ data, width: 40, height: 36 }, box, 10, 'blur');
      expect(out.data.every((got) => got === value)).toBe(true);
    }
  });

  it('can smooth nothing but averaged cells', () => {
    type Smoothed = Parameters<typeof smooth>[0];
    expectTypeOf<CellMeans>().toExtend<Smoothed>();
    expectTypeOf<FramePixels>().not.toExtend<Smoothed>();
    expectTypeOf<ImageData>().not.toExtend<Smoothed>();
    expectTypeOf<Pick<CellMeans, 'columns' | 'rows' | 'means'>>().not.toExtend<Smoothed>();
  });
});

describe('Solid', () => {
  it('fills the region with its colour, whatever the frame holds there', () => {
    const random = randomIn(29);
    const box = boxOf(50, -6, 40, 30);
    const seen = boxOf(50, 0, 30, 24);
    for (let run = 0; run < 20; run += 1) {
      const rgb = [random(256), random(256), random(256)];
      const color = `#${rgb.map((value) => value.toString(16).padStart(2, '0')).join('')}`;
      const doc = docOf(draft.mosaic(box, 'solid', color));
      for (const isOpaque of [true, false]) {
        const frame = randomFrame(80, 60, random, !isOpaque);
        const data = composeBase(frame, doc, undefined, wholeOf(frame));
        const filled = copyRows({ ...frame, data }, seen);
        expect([...filled]).toEqual(Array.from({ length: 30 * 24 }, () => [...rgb, 255]).flat());
      }
    }
  });

  it('is refused without a colour instead of leaving the region as it is', () => {
    const frame = randomFrame(40, 40, randomIn(2));
    const doc = docOf({ kind: 'mosaic', box: boxOf(5, 5, 9, 9), block: 12, mode: 'solid' });
    expect(() => composeBase(frame, doc, undefined, wholeOf(frame))).toThrow(RangeError);
  });
});

describe('a mosaic at the limits', () => {
  it.each(MODES)('%s paints nothing outside its box', (mode) => {
    const frame = randomFrame(60, 50, randomIn(17));
    for (const box of [boxOf(20, 10, 25, 31), boxOf(-7, -5, 30, 30), boxOf(51, 44, 30, 30)]) {
      const out = mosaicked(frame, box, 12, mode);
      const changed = (x: number, y: number): boolean =>
        pixel(out, x, y).join() !== pixel(frame, x, y).join();
      const wrong: string[] = [];
      for (let y = 0; y < 50; y += 1) {
        for (let x = 0; x < 60; x += 1) {
          const inBox = x >= box.x && x < box.x + box.width && y >= box.y && y < box.y + box.height;
          if (changed(x, y) !== inBox) wrong.push(`${x},${y}`);
        }
      }
      expect(wrong).toEqual([]);
    }
  });

  it('Blur equals Pixelate where the region is one cell', () => {
    const frame = randomFrame(60, 50, randomIn(19));
    for (const box of [
      boxOf(30, 20, 1, 1),
      boxOf(59, 49, 1, 1),
      boxOf(7, 3, 11, 5),
      boxOf(-20, -20, 27, 25),
      boxOf(20, 20, 23, 12),
    ]) {
      const blurred = mosaicked(frame, box, 12, 'blur');
      expect(blurred.data).toEqual(mosaicked(frame, box, 12, 'pixelate').data);
      expect(blurred.data).not.toEqual(frame.data);
    }
  });
});
