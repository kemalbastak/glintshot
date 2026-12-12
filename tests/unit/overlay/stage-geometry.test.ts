import { describe, expect, it } from 'vitest';
import { stageGeometry } from '../../../src/windows/overlay/selection/placement';
import layouts from '../../../crates/glintshot-core/tests/fixtures/geometry/layouts.json';

describe('stage geometry', () => {
  it('stage-geometry-dpr', () => {
    const monitors = Object.values(layouts.layouts).flatMap((layout) => layout.monitors);
    expect(new Set(monitors.map((m) => m.scale))).toEqual(new Set([1, 1.5, 2]));
    for (const { logical, physical, scale } of monitors) {
      const got = stageGeometry({
        logicalWidth: logical.width,
        logicalHeight: logical.height,
        scale,
      });
      expect(got).toEqual({
        cssWidth: logical.width,
        cssHeight: logical.height,
        pixelRatio: scale,
        contentScale: 1 / scale,
      });
      expect(got.cssWidth * got.pixelRatio).toBe(physical.width);
      expect(got.cssHeight * got.pixelRatio).toBe(physical.height);
    }
  });

  it('covers every physical pixel when the logical size is fractional', () => {
    for (const scale of [1.25, 1.5, 1.75]) {
      for (let physical = 1000; physical < 4000; physical += 1) {
        const got = stageGeometry({
          logicalWidth: physical / scale,
          logicalHeight: physical / scale,
          scale,
        });
        expect(Math.trunc(got.cssWidth * got.pixelRatio)).toBe(physical);
      }
    }
  });

  it('rejects a scale that cannot map pixels', () => {
    for (const scale of [0, -1, Number.NaN]) {
      expect(() => stageGeometry({ logicalWidth: 10, logicalHeight: 10, scale })).toThrow(
        RangeError,
      );
    }
  });
});
