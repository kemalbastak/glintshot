import { describe, expect, it } from 'vitest';
import { MAX_STROKE_POINTS, simplifyRadial } from '../../../src/annotation/smoothing';

describe('simplifyRadial', () => {
  it('smoothing-fewer-points-endpoints', () => {
    const flat: number[] = [];
    for (let i = 0; i <= 100; i += 1) flat.push(i * 0.5, Math.sin(i / 10));
    const out = simplifyRadial(flat, 2);
    expect(out.length).toBeLessThan(flat.length);
    expect(out.length % 2).toBe(0);
    expect(out.slice(0, 2)).toEqual(flat.slice(0, 2));
    expect(out.slice(-2)).toEqual(flat.slice(-2));
  });

  it('keeps a single point and short input unchanged', () => {
    expect(simplifyRadial([3, 4], 5)).toEqual([3, 4]);
    expect(simplifyRadial([], 5)).toEqual([]);
    expect(simplifyRadial([0, 0, 10, 0], 5)).toEqual([0, 0, 10, 0]);
  });

  it('tolerance 0 keeps every point', () => {
    const flat = [0, 0, 1, 1, 2, 2];
    expect(simplifyRadial(flat, 0)).toEqual(flat);
  });

  it('rejects an odd length or a negative tolerance', () => {
    expect(() => simplifyRadial([1, 2, 3], 1)).toThrow(RangeError);
    expect(() => simplifyRadial([1, 2], -1)).toThrow(RangeError);
  });

  it('bounds strokes at 20 000 points', () => {
    expect(MAX_STROKE_POINTS).toBe(20_000);
  });
});
