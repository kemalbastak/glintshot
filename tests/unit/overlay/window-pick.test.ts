import { describe, expect, it } from 'vitest';
import type { WindowRectView } from '../../../src/ipc/types';
import { windowAt } from '../../../src/windows/overlay/selection/window-pick';

const front: WindowRectView = { id: 9, x: 100, y: 50, width: 200, height: 100 };
const back: WindowRectView = { id: 3, x: 0, y: 0, width: 400, height: 300 };
const right: WindowRectView = { id: 7, x: 400, y: 0, width: 100, height: 300 };
const windows = [front, back, right];

const idAt = (x: number, y: number, list = windows): number | null =>
  windowAt(list, { x, y })?.id ?? null;

describe('windowAt', () => {
  it('finds the topmost window under the point', () => {
    expect(idAt(150, 80)).toBe(9);
    expect(idAt(150, 80, [back, front])).toBe(3);
    expect(idAt(20, 20)).toBe(3);
  });

  it('finds nothing outside every window and in an empty list', () => {
    expect(idAt(450, 301)).toBeNull();
    expect(idAt(501, 10)).toBeNull();
    expect(idAt(10, 10, [])).toBeNull();
  });

  it('gives a shared edge to the window that starts there', () => {
    expect(idAt(399, 10)).toBe(3);
    expect(idAt(400, 10)).toBe(7);
    expect(idAt(400, 10, [right, back])).toBe(7);
  });

  it('includes the left and top edges and excludes the right and bottom edges', () => {
    const only = [front];
    expect(idAt(100, 50, only)).toBe(9);
    expect(idAt(299, 149, only)).toBe(9);
    for (const [x, y] of [
      [99, 50],
      [100, 49],
      [300, 80],
      [150, 150],
    ] as const) {
      expect(idAt(x, y, only), `${x},${y}`).toBeNull();
    }
  });
});
