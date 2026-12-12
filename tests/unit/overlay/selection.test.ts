import { describe, expect, it } from 'vitest';
import type { Box, Modifiers, Pt } from '../../../src/annotation';
import {
  clearSel,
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

  it('hit-tests handles before inside, the nearest handle first', () => {
    const state = selected({ x: 100, y: 100, width: 200, height: 100 });
    const handle = (h: Handle) => ({ kind: 'handle', handle: h });
    expect(hitTest(initialSel, { x: 100, y: 100 }, 8)).toEqual(outside);
    expect(hitTest(state, { x: 94, y: 107 }, 8)).toEqual(handle('nw'));
    expect(hitTest(state, { x: 200, y: 208 }, 8)).toEqual(handle('s'));
    expect(hitTest(state, { x: 200, y: 209 }, 8)).toEqual(outside);
    expect(hitTest(state, { x: 150, y: 150 }, 8)).toEqual({ kind: 'inside' });
    const tiny = selected({ x: 100, y: 100, width: 6, height: 6 });
    expect(hitTest(tiny, { x: 106, y: 106 }, 8)).toEqual(handle('se'));
  });
});
