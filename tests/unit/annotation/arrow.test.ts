import { describe, expect, it } from 'vitest';
import {
  arrowControl,
  arrowHeads,
  arrowPolyline,
  arrowShaft,
  arrowStyleOf,
  withArrowStyle,
  type ArrowShape,
} from '../../../src/annotation/arrow';
import type { Pt } from '../../../src/annotation/types';
import { arrowOf } from '../../setup/shapes';

const at = (x: number, y: number): Pt => ({ x, y });
const right = [at(0, 0), at(100, 0)] as const;
const down = [at(10, 10), at(10, 110)] as const;

function expectPoints(got: readonly number[], expected: readonly number[], digits = 9): void {
  expect(got).toHaveLength(expected.length);
  got.forEach((value, i) => expect(value, `value ${i}`).toBeCloseTo(expected[i] as number, digits));
}

const flat = (points: readonly Pt[]): number[] => points.flatMap(({ x, y }) => [x, y]);

describe('arrow geometry', () => {
  it('reads an arrow without a style as straight', () => {
    expect(arrowStyleOf(arrowOf(...right))).toBe('straight');
    expect(arrowStyleOf(arrowOf(...right, { style: 'double' }))).toBe('double');
  });

  it.each<[string, ArrowShape, Pt, number[]]>([
    [
      'bulges upward from left to right',
      arrowOf(...right, { style: 'curved', bend: 0.2 }),
      at(50, -20),
      [0, 0, 100 / 3, -40 / 3, 200 / 3, -40 / 3, 100, 0],
    ],
    [
      'bulges to the right on the way down',
      arrowOf(...down, { style: 'curved', bend: 0.3 }),
      at(40, 60),
      [10, 10, 30, 130 / 3, 30, 230 / 3, 10, 110],
    ],
    [
      'bulges to the other side with a negative bend',
      arrowOf(...right, { style: 'curved', bend: -0.5 }),
      at(50, 50),
      [0, 0, 100 / 3, 100 / 3, 200 / 3, 100 / 3, 100, 0],
    ],
    [
      'takes the default bend when a curved arrow has none',
      arrowOf(...right, { style: 'curved' }),
      at(50, -20),
      [0, 0, 100 / 3, -40 / 3, 200 / 3, -40 / 3, 100, 0],
    ],
  ])('a curve %s', (_name, arrow, control, shaft) => {
    expectPoints(flat([arrowControl(arrow)]), flat([control]));
    expectPoints(arrowShaft(arrow), shaft, 2);
  });

  it('draws a curve with the same numbers wherever a crop puts it', () => {
    const shaftAt = (x: number, y: number) =>
      arrowShaft(arrowOf(at(x, y), at(x + 160, y - 40), { style: 'curved', bend: 0.2 }));
    const moved = shaftAt(-30, 90).map((v, i) => Math.fround(v) + (i % 2 === 0 ? 60 : 40));
    expect(shaftAt(30, 130).map(Math.fround)).toEqual(moved);
  });

  it('samples the curve in 24 pieces from end to end', () => {
    const points = arrowPolyline(arrowOf(...right, { style: 'curved', bend: 0.2 }));
    expect(points).toHaveLength(50);
    expectPoints(points.slice(0, 2), [0, 0]);
    expectPoints(points.slice(24, 26), [50, -10]);
    expectPoints(points.slice(-2), [100, 0]);
  });

  it.each(['straight', 'double'] as const)('a %s shaft ignores the stored bend', (style) => {
    const arrow = arrowOf(...right, { style, bend: 0.2 });
    expect(arrowShaft(arrow)).toEqual([0, 0, 100, 0]);
    expect(arrowPolyline(arrow)).toEqual([0, 0, 100, 0]);
  });

  it('points the head of a curve along its end tangent', () => {
    const arrow = arrowOf(at(0, 0), at(100, 0), { style: 'curved', bend: 0.375, headSize: 10 });
    const [head, ...more] = arrowHeads(arrow);
    expect(more).toEqual([]);
    expectPoints(flat(head ?? []), [100, 0, 89, -2, 95, -10]);
  });

  it('gives a double arrow a head at each end, turned away from the other', () => {
    const heads = arrowHeads(arrowOf(...right, { style: 'double', headSize: 10 }));
    expect(heads).toHaveLength(2);
    expectPoints(flat(heads.flat()), [100, 0, 90, 5, 90, -5, 0, 0, 10, -5, 10, 5]);
  });
});

describe('withArrowStyle', () => {
  it('keeps the bend in every style and gives one to an arrow that becomes curved', () => {
    const plain = arrowOf(...right);
    const bent = arrowOf(...right, { style: 'curved', bend: 0.35 });
    expect(withArrowStyle(plain, 'double')).toEqual({ ...plain, style: 'double' });
    expect(withArrowStyle(plain, 'curved')).toEqual({ ...plain, style: 'curved', bend: 0.2 });
    expect(withArrowStyle(withArrowStyle(bent, 'straight'), 'curved')).toEqual(bent);
  });
});
