import { describe, expect, it } from 'vitest';
import type { Box } from '../../../src/annotation';
import { placeToolbar, sizeLabelValues } from '../../../src/annotation-ui/placement';
import { placeLoupe, placeSizeLabel } from '../../../src/windows/overlay/selection/placement';
import layouts from '../../../crates/glintshot-core/tests/fixtures/geometry/layouts.json';

const monitor: Box = { x: 0, y: 0, width: 1728, height: 1117 };
const toolbar = { width: 640, height: 50 };

describe('placement', () => {
  it('toolbar-placement-cases', () => {
    const cases: Array<[string, Box, ReturnType<typeof placeToolbar>]> = [
      [
        'plenty of room, centred below',
        { x: 400, y: 210, width: 560, height: 340 },
        { x: 360, y: 558, placement: 'below' },
      ],
      [
        'exactly fits below',
        { x: 400, y: 500, width: 640, height: 559 },
        { x: 400, y: 1067, placement: 'below' },
      ],
      [
        'one px short below flips above',
        { x: 400, y: 500, width: 640, height: 560 },
        { x: 400, y: 442, placement: 'above' },
      ],
      [
        'left edge clamps',
        { x: 0, y: 100, width: 100, height: 100 },
        { x: 0, y: 208, placement: 'below' },
      ],
      [
        'right edge clamps',
        { x: 1700, y: 100, width: 28, height: 100 },
        { x: 1088, y: 208, placement: 'below' },
      ],
      ['full monitor docks inside', monitor, { x: 544, y: 1059, placement: 'inside' }],
    ];
    for (const [name, sel, expected] of cases) {
      expect(placeToolbar(sel, toolbar, monitor), name).toEqual(expected);
    }
    const shifted = { x: -1920, y: -1080, width: 1920, height: 1080 };
    expect(placeToolbar(shifted, toolbar, shifted)).toEqual({
      x: -1280,
      y: -58,
      placement: 'inside',
    });
  });

  it('prop-toolbar-inside-monitor', () => {
    let seed = 7;
    const next = (): number => {
      seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
      return seed / 0x7fffffff;
    };
    const failures: string[] = [];
    for (const { logical } of Object.values(layouts.layouts).flatMap((l) => l.monitors)) {
      for (let i = 0; i < 300; i += 1) {
        const width = next() * logical.width;
        const height = next() * logical.height;
        const sel = {
          x: logical.x + next() * (logical.width - width),
          y: logical.y + next() * (logical.height - height),
          width,
          height,
        };
        const size = { width: 40 + next() * 700, height: 36 + next() * 60 };
        const got = placeToolbar(sel, size, logical);
        const inside =
          got.x >= logical.x &&
          got.y >= logical.y &&
          got.x + size.width <= logical.x + logical.width + 1e-6 &&
          got.y + size.height <= logical.y + logical.height + 1e-6;
        if (!inside) failures.push(JSON.stringify({ logical, sel, size, got }));
      }
    }
    expect(failures.slice(0, 3)).toEqual([]);
  });

  it('size-label-values-scales', () => {
    const logical = { x: 10, y: 20, width: 560, height: 340.6 };
    const expected = { 1: [560, 341], 1.5: [840, 511], 2: [1120, 681] };
    for (const [key, [w, h]] of Object.entries(expected)) {
      const scale = Number(key);
      const physical = {
        x: logical.x * scale,
        y: logical.y * scale,
        width: logical.width * scale,
        height: logical.height * scale,
      };
      expect(sizeLabelValues(physical), key).toEqual({ w, h });
    }
  });

  it('size-label-flip', () => {
    const size = { width: 120, height: 28 };
    const at = (y: number, x = 400): Box => ({ x, y, width: 300, height: 200 });
    expect(placeSizeLabel(at(210), size, monitor)).toEqual({ x: 400, y: 176, inside: false });
    expect(placeSizeLabel(at(32), size, monitor)).toEqual({ x: 400, y: 0, inside: false });
    expect(placeSizeLabel(at(31.9), size, monitor)).toEqual({ x: 406, y: 37.9, inside: true });
    expect(placeSizeLabel(at(300, 1700), size, monitor).x).toBe(1608);
  });

  it('places the loupe beside the cursor and flips at every monitor edge', () => {
    const size = { width: 120, height: 142 };
    const corners: Array<[string, number, number, number, number]> = [
      ['centre', 800, 500, 820, 520],
      ['top-left', 0, 0, 20, 20],
      ['right', 1600, 500, 1460, 520],
      ['bottom', 800, 1000, 820, 838],
      ['bottom-right', 1728, 1117, 1588, 955],
    ];
    for (const [name, x, y, left, top] of corners) {
      expect(placeLoupe({ x, y }, size, monitor), name).toEqual({ x: left, y: top });
    }
    const small = { x: 0, y: 0, width: 130, height: 150 };
    expect(placeLoupe({ x: 60, y: 60 }, size, small)).toEqual({ x: 0, y: 0 });
  });
});
