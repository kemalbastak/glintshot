import { describe, expect, it } from 'vitest';
import { without } from '../../../src/annotation/geometry';
import type { Box } from '../../../src/annotation';
import { boxOf } from '../../setup/shapes';

const box = boxOf(2, 3, 10, 8);

function pixels(boxes: readonly Box[]): string[] {
  return boxes.flatMap(({ x, y, width, height }) =>
    Array.from(
      { length: width * height },
      (_, i) => `${x + (i % width)},${y + Math.floor(i / width)}`,
    ),
  );
}

describe('without', () => {
  it.each<[string, Box | null]>([
    ['no hole', null],
    ['a hole beside it', boxOf(12, 3, 4, 4)],
    ['a hole in the middle', boxOf(5, 5, 3, 2)],
    ['a hole over a corner', boxOf(0, 0, 6, 6)],
    ['a hole over a whole side', boxOf(8, 0, 20, 30)],
    ['a hole that contains it', boxOf(0, 0, 40, 40)],
  ])('gives every pixel outside %s once', (_name, hole) => {
    const inHole = new Set(hole ? pixels([hole]) : []);
    const expected = pixels([box]).filter((pixel) => !inHole.has(pixel));
    expect(pixels(without(box, hole)).sort()).toEqual(expected.sort());
  });
});
