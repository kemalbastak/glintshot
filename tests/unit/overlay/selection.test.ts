import { describe, expect, it } from 'vitest';
import type { Box, Modifiers, Pt } from '../../../src/annotation';
import {
  HANDLES,
  clearSel,
  handlePoint,
  hitTest,
  initialSel,
  selDown,
  selMove,
  selUp,
  type Handle,
  type SelState,
} from '../../../src/windows/overlay/selection/selection-machine';

const free: Modifiers = { shift: false, alt: false, meta: false, ctrl: false };
const shift: Modifiers = { ...free, shift: true };
const bounds: Box = { x: 0, y: 0, width: 1000, height: 800 };
const outside = { kind: 'outside' } as const;

function create(from: Pt, to: Pt, m = free, within = bounds) {
  const moved = selMove(selDown(initialSel, from, outside), to, m, within);
  return { moved, up: selUp(moved, to, m, within) };
}

function selected(rect: Box): SelState {
  return { ...initialSel, phase: 'selected', rect };
}

function resize(rect: Box, handle: Handle, from: Pt, to: Pt, m = free): SelState {
  const down = selDown(selected(rect), from, { kind: 'handle', handle });
  return selUp(selMove(down, to, m, bounds), to, m, bounds).state;
}

describe('selection machine', () => {
  it('creates a normalised selection in any drag direction', () => {
    const { moved, up } = create({ x: 300, y: 200 }, { x: 100, y: 50 });
    expect(moved.phase).toBe('creating');
    expect(up).toEqual({
      state: selected({ x: 100, y: 50, width: 200, height: 150 }),
      cancelled: false,
    });
  });

  it('clamp-at-edge', () => {
    const negative = { x: -1920, y: -200, width: 1920, height: 1080 };
    expect(create({ x: 900, y: 700 }, { x: 5000, y: 5000 }).up.state.rect).toEqual({
      x: 900,
      y: 700,
      width: 100,
      height: 100,
    });
    expect(create({ x: -100, y: 0 }, { x: -9000, y: -9000 }, free, negative).up.state.rect).toEqual(
      { x: -1920, y: -200, width: 1820, height: 200 },
    );
  });

  it('shift-ratio-1px', () => {
    const square = create({ x: 100, y: 100 }, { x: 260, y: 150 }, shift).up.state.rect;
    expect(square).toEqual({ x: 100, y: 100, width: 160, height: 160 });

    const rect = { x: 200, y: 200, width: 161, height: 90 };
    const ratio = rect.width / rect.height;
    const drags: Array<[Handle, Pt, Pt]> = [
      ['se', { x: 361, y: 290 }, { x: 503, y: 301 }],
      ['nw', { x: 200, y: 200 }, { x: 33, y: 190 }],
      ['ne', { x: 361, y: 200 }, { x: 4000, y: -50 }],
      ['e', { x: 361, y: 245 }, { x: 640, y: 245 }],
      ['n', { x: 280, y: 200 }, { x: 280, y: 37 }],
    ];
    for (const [handle, from, to] of drags) {
      const got = resize(rect, handle, from, to, shift).rect as Box;
      expect(got.width, handle).toBeGreaterThan(rect.width);
      expect(Math.abs(got.width - got.height * ratio), handle).toBeLessThanOrEqual(1);
    }

    const wide = { x: 202, y: 200, width: 300, height: 60 };
    expect(resize(wide, 'se', { x: 502, y: 260 }, { x: 4000, y: 260 }, shift).rect).toEqual({
      x: 202,
      y: 200,
      width: 795,
      height: 159,
    });
  });

  it('keeps the ratio of the rect at pointer down through a long shift drag', () => {
    const rect = { x: 100, y: 100, width: 301, height: 97 };
    let state = selDown(selected(rect), { x: 401, y: 197 }, { kind: 'handle', handle: 'se' });
    for (let x = 401; x > 90; x -= 1) state = selMove(state, { x, y: 100 }, shift, bounds);
    for (let x = 90; x <= 701; x += 1) state = selMove(state, { x, y: 100 }, shift, bounds);
    expect(state.rect).toEqual({ x: 100, y: 100, width: 602, height: 194 });
  });

  it('resizes only the dragged edges and keeps the grab offset', () => {
    const rect = { x: 100, y: 100, width: 200, height: 100 };
    expect(resize(rect, 'e', { x: 303, y: 152 }, { x: 353, y: 500 }).rect).toEqual({
      ...rect,
      width: 250,
    });
    expect(resize(rect, 'nw', { x: 98, y: 98 }, { x: 48, y: 78 }).rect).toEqual({
      x: 50,
      y: 80,
      width: 250,
      height: 120,
    });
    expect(resize(rect, 'w', { x: 100, y: 150 }, { x: 400, y: 150 }).rect).toEqual({
      ...rect,
      x: 300,
      width: 100,
    });
  });

  it('move-keeps-size', () => {
    const rect = { x: 100, y: 100, width: 200, height: 100 };
    const grab = { x: 150, y: 120 };
    const down = selDown(selected(rect), grab, { kind: 'inside' });
    expect(down.phase).toBe('moving');
    const free1 = selMove(down, { x: 170, y: 90 }, free, bounds);
    expect(free1.rect).toEqual({ ...rect, x: 120, y: 70 });
    const clamped = selUp(free1, { x: 5000, y: -5000 }, free, bounds);
    expect(clamped).toEqual({
      state: selected({ x: 800, y: 0, width: 200, height: 100 }),
      cancelled: false,
    });
  });

  it('min-2px-cancel', () => {
    const origin = { x: 10, y: 10 };
    const cases: Array<[Pt, boolean]> = [
      [{ x: 10, y: 10 }, true],
      [{ x: 11.9, y: 40 }, true],
      [{ x: 40, y: 11.9 }, true],
      [{ x: 12, y: 12 }, false],
    ];
    for (const [to, cancelled] of cases) {
      const { up } = create(origin, to);
      expect(up.cancelled, `${to.x},${to.y}`).toBe(cancelled);
      expect(up.state.phase).toBe(cancelled ? 'idle' : 'selected');
    }
  });

  it('ignores moves and releases without a drag', () => {
    const state = selected({ x: 1, y: 1, width: 10, height: 10 });
    expect(selMove(state, { x: 50, y: 50 }, free, bounds)).toBe(state);
    expect(selUp(initialSel, { x: 50, y: 50 }, free, bounds)).toEqual({
      state: initialSel,
      cancelled: false,
    });
    expect(clearSel()).toEqual(initialSel);
  });

  describe('hit test', () => {
    const TARGET = 36;
    const centred = { size: TARGET, maxReachInside: TARGET };
    const at = (rect: Box, x: number, y: number, target = centred) =>
      hitTest(selected(rect), { x, y }, target, bounds);
    const handle = (h: Handle) => ({ kind: 'handle', handle: h });
    const inside = { kind: 'inside' };

    function targetSize(rect: Box, h: Handle): { width: number; height: number } {
      const centre = handlePoint(rect, h);
      const grabs = (x: number, y: number): boolean => {
        const hit = at(rect, x, y);
        return hit.kind === 'handle' && hit.handle === h;
      };
      const reach = (dx: number, dy: number): number => {
        let steps = 0;
        while (grabs(centre.x + dx * (steps + 1), centre.y + dy * (steps + 1))) steps += 1;
        return steps;
      };
      return { width: reach(-1, 0) + reach(1, 0), height: reach(0, -1) + reach(0, 1) };
    }

    it('gives every handle a target of 36 around its centre', () => {
      const rect = { x: 300, y: 300, width: 200, height: 100 };
      expect(hitTest(initialSel, { x: 300, y: 300 }, centred, bounds)).toEqual(outside);
      for (const h of HANDLES) {
        const { width, height } = targetSize(rect, h);
        expect(Math.min(width, height), h).toBeGreaterThanOrEqual(TARGET - 1);
      }
      expect(at(rect, 282, 282)).toEqual(handle('nw'));
      expect(at(rect, 281, 300)).toEqual(outside);
      expect(at(rect, 400, 418)).toEqual(handle('s'));
      expect(at(rect, 400, 419)).toEqual(outside);
      expect(at(rect, 400, 382)).toEqual(inside);
      expect(at(rect, 340, 310)).toEqual(inside);
    });

    it('gives the size that a smaller inner reach frees to the outside', () => {
      const rect = { x: 300, y: 300, width: 200, height: 200 };
      const shallow = { size: TARGET, maxReachInside: 9 };
      expect(at(rect, 308, 400, shallow)).toEqual(handle('w'));
      expect(at(rect, 309, 400, shallow)).toEqual(inside);
      expect(at(rect, 273, 400, shallow)).toEqual(handle('w'));
      expect(at(rect, 272, 400, shallow)).toEqual(outside);
    });

    it('moves the target inwards where the frame leaves no room outside', () => {
      const full = { ...bounds };
      for (const h of HANDLES) {
        const { width, height } = targetSize(full, h);
        expect(Math.min(width, height), h).toBeGreaterThanOrEqual(TARGET - 1);
      }
      expect(at(full, 35, 35)).toEqual(handle('nw'));
      expect(at(full, 36, 36)).toEqual(inside);
      expect(at({ x: 10, y: 300, width: 200, height: 200 }, 35, 400)).toEqual(handle('w'));
      expect(at({ x: 10, y: 300, width: 200, height: 200 }, 36, 400)).toEqual(inside);
    });

    it('keeps the middle third for moving and returns the lost room outside', () => {
      const small = { x: 300, y: 300, width: 30, height: 30 };
      expect(at(small, 315, 309)).toEqual(handle('n'));
      for (const p of [310, 315, 320]) expect(at(small, p, p), `${p}`).toEqual(inside);
      expect(at(small, 315, 274)).toEqual(handle('n'));
      expect(at(small, 315, 273)).toEqual(outside);
      expect(at(small, 356, 356)).toEqual(handle('se'));
      expect(at(small, 357, 356)).toEqual(outside);
    });

    it('can move a selection of any size and reach each of its handles', () => {
      const origins = [0, 1, 17, 400];
      const unreachable: string[] = [];
      for (const origin of origins) {
        for (let width = 2; width <= 120; width += 1) {
          for (const height of [2, 3, 9, 30, 54, 120]) {
            const rect = { x: origin, y: origin, width, height };
            const middle = { x: origin + width / 2, y: origin + height / 2 };
            const centre = at(rect, Math.round(middle.x), Math.round(middle.y));
            if (centre.kind !== 'inside') unreachable.push(`move ${JSON.stringify(rect)}`);
            for (const h of HANDLES) {
              const point = handlePoint(rect, h);
              const hit = at(rect, point.x, point.y);
              if (hit.kind !== 'handle' || hit.handle !== h) {
                unreachable.push(`${h} ${JSON.stringify(rect)}`);
              }
            }
          }
        }
      }
      expect(unreachable.slice(0, 5)).toEqual([]);
    });

    it('chooses the handle nearest to the pointer where targets overlap', () => {
      const narrow = { x: 300, y: 300, width: 24, height: 200 };
      expect(at(narrow, 312, 285)).toEqual(handle('n'));
      expect(at(narrow, 304, 285)).toEqual(handle('nw'));
      expect(at(narrow, 320, 285)).toEqual(handle('ne'));
      expect(at(narrow, 290, 400)).toEqual(handle('w'));
    });
  });
});
