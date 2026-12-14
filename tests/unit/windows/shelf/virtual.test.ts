// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { spanOf, startsOf, windowOf } from '../../../../src/windows/shelf/virtual';

const cards = { viewport: 1000, itemSize: 200, gap: 12, count: 5000, overscan: 2 };

describe('windowOf', () => {
  it.each([
    ['at the start', 0, { first: 0, last: 6, before: 0, after: 1058516 }],
    ['in the middle', 21200, { first: 98, last: 106, before: 20776, after: 1037316 }],
    ['at the end', 1058988, { first: 4993, last: 4999, before: 1058516, after: 0 }],
    ['past the end', 9999999, { first: 4997, last: 4999, before: 1059364, after: 0 }],
  ])('holds the visible cards and the overscan %s', (_name, offset, expected) => {
    expect(windowOf({ ...cards, offset })).toEqual(expected);
  });

  it('leaves out a card whose last pixel has scrolled away', () => {
    expect(windowOf({ ...cards, overscan: 0, offset: 199 }).first).toBe(0);
    expect(windowOf({ ...cards, overscan: 0, offset: 200 }).first).toBe(1);
  });

  it('takes in a card with its first visible pixel', () => {
    expect(windowOf({ ...cards, overscan: 0, offset: 0, viewport: 212 }).last).toBe(0);
    expect(windowOf({ ...cards, overscan: 0, offset: 0, viewport: 213 }).last).toBe(1);
  });

  it('is empty for no items and whole for one', () => {
    const nothing = { first: 0, last: -1, before: 0, after: 0 };
    expect(windowOf({ ...cards, offset: 0, count: 0 })).toEqual(nothing);
    expect(windowOf({ ...cards, offset: 0, count: 1 })).toEqual({ ...nothing, last: 0 });
  });

  it('follows rows of two heights', () => {
    const itemSize = startsOf([80, 60, 80, 60, 60], 8);
    const rows = { offset: 88, viewport: 70, itemSize, gap: 8, count: 5, overscan: 0 };
    expect(windowOf(rows)).toEqual({ first: 1, last: 2, before: 88, after: 136 });
    expect(spanOf(2, itemSize, 8)).toEqual({ start: 156, end: 236 });
  });
});
