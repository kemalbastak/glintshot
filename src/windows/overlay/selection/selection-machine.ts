import { clampPt, normalizeBox, type Box, type Modifiers, type Pt } from '../../../annotation';

export type Handle = 'nw' | 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w';
export type Hit = { kind: 'handle'; handle: Handle } | { kind: 'inside' } | { kind: 'outside' };

export interface SelState {
  phase: 'idle' | 'creating' | 'selected' | 'resizing' | 'moving';
  rect: Box | null;
  anchor: Pt | null;
  handle: Handle | null;
  grab: Pt | null;
  start: Box | null;
}

type Direction = -1 | 0 | 1;

export const HANDLES: readonly Handle[] = ['nw', 'ne', 'se', 'sw', 'n', 'e', 's', 'w'];
export const MIN_SELECTION_PX = 2;
const ROUNDING_NOISE_PX = 1e-6;

export const initialSel: SelState = Object.freeze({
  phase: 'idle',
  rect: null,
  anchor: null,
  handle: null,
  grab: null,
  start: null,
});

function directions(handle: Handle): { x: Direction; y: Direction } {
  return {
    x: handle.includes('w') ? -1 : handle.includes('e') ? 1 : 0,
    y: handle.includes('n') ? -1 : handle.includes('s') ? 1 : 0,
  };
}

export function handlePoint(rect: Box, handle: Handle): Pt {
  const { x, y } = directions(handle);
  return {
    x: rect.x + (rect.width * (x + 1)) / 2,
    y: rect.y + (rect.height * (y + 1)) / 2,
  };
}

function contains(rect: Box, p: Pt): boolean {
  return (
    p.x >= rect.x && p.y >= rect.y && p.x <= rect.x + rect.width && p.y <= rect.y + rect.height
  );
}

export interface HandleTarget {
  size: number;
  maxReachInside: number;
}

function withinTarget(
  pointer: number,
  centre: number,
  outward: Direction,
  side: number,
  target: HandleTarget,
  frame: { start: number; end: number },
): boolean {
  const { size, maxReachInside } = target;
  if (outward === 0) return Math.abs(pointer - centre) <= size / 2;
  const roomOutside = outward < 0 ? centre - frame.start : frame.end - centre;
  const reachInside = Math.min(side / 3, maxReachInside, Math.max(size / 2, size - roomOutside));
  const depth = (centre - pointer) * outward;
  return depth < reachInside && depth >= reachInside - size;
}

export function hitTest(s: SelState, p: Pt, handleTarget: HandleTarget, bounds: Box): Hit {
  const rect = s.rect;
  if (!rect) return { kind: 'outside' };
  const columns = { start: bounds.x, end: bounds.x + bounds.width };
  const rows = { start: bounds.y, end: bounds.y + bounds.height };
  let nearest: Handle | null = null;
  let best = Number.POSITIVE_INFINITY;
  for (const handle of HANDLES) {
    const at = handlePoint(rect, handle);
    const outward = directions(handle);
    const distance = Math.hypot(p.x - at.x, p.y - at.y);
    if (
      distance < best &&
      withinTarget(p.x, at.x, outward.x, rect.width, handleTarget, columns) &&
      withinTarget(p.y, at.y, outward.y, rect.height, handleTarget, rows)
    ) {
      nearest = handle;
      best = distance;
    }
  }
  if (nearest) return { kind: 'handle', handle: nearest };
  return { kind: contains(rect, p) ? 'inside' : 'outside' };
}

export function selDown(s: SelState, p: Pt, hit: Hit): SelState {
  if (s.rect && hit.kind === 'handle') {
    const at = handlePoint(s.rect, hit.handle);
    return {
      ...initialSel,
      phase: 'resizing',
      rect: s.rect,
      handle: hit.handle,
      grab: { x: p.x - at.x, y: p.y - at.y },
      start: s.rect,
    };
  }
  if (s.rect && hit.kind === 'inside') {
    return {
      ...initialSel,
      phase: 'moving',
      rect: s.rect,
      grab: { x: p.x - s.rect.x, y: p.y - s.rect.y },
      start: s.rect,
    };
  }
  return {
    ...initialSel,
    phase: 'creating',
    rect: { x: p.x, y: p.y, width: 0, height: 0 },
    anchor: p,
  };
}

function fitRatio(
  width: number,
  ratio: number,
  max: { width: number; height: number },
): { width: number; height: number } {
  const bounded = Math.min(width, max.width, max.height * ratio);
  const wide = ratio >= 1;
  const factor = wide ? ratio : 1 / ratio;
  const ideal = wide ? bounded / ratio : bounded;
  const maxShort = wide ? max.height : max.width;
  const maxLong = wide ? max.width : max.height;
  const rounded = Math.round(ideal);
  const overflows = rounded > maxShort || Math.round(rounded * factor) > maxLong;
  const short = overflows ? Math.floor(ideal) : rounded;
  const long = Math.min(Math.round(short * factor), maxLong);
  return wide ? { width: long, height: short } : { width: short, height: long };
}

function ratioCorner(anchor: Pt, p: Pt, ratio: number, outward: Pt, bounds: Box): Box {
  const toLeft = (p.x - anchor.x || outward.x) < 0;
  const toTop = (p.y - anchor.y || outward.y) < 0;
  const size = fitRatio(
    Math.max(Math.abs(p.x - anchor.x), Math.abs(p.y - anchor.y) * ratio),
    ratio,
    {
      width: toLeft ? anchor.x - bounds.x : bounds.x + bounds.width - anchor.x,
      height: toTop ? anchor.y - bounds.y : bounds.y + bounds.height - anchor.y,
    },
  );
  return {
    x: toLeft ? anchor.x - size.width : anchor.x,
    y: toTop ? anchor.y - size.height : anchor.y,
    ...size,
  };
}

function centredSpan(centre: number, length: number, from: number, to: number): number {
  return Math.min(to - length, Math.max(from, Math.round(centre - length / 2)));
}

function ratioEdge(start: Box, anchor: Pt, p: Pt, axis: 'x' | 'y', bounds: Box): Box {
  const ratio = start.width / start.height;
  const right = bounds.x + bounds.width;
  const bottom = bounds.y + bounds.height;
  if (axis === 'x') {
    const toLeft = p.x < anchor.x;
    const size = fitRatio(Math.abs(p.x - anchor.x), ratio, {
      width: toLeft ? anchor.x - bounds.x : right - anchor.x,
      height: bounds.height,
    });
    const y = centredSpan(start.y + start.height / 2, size.height, bounds.y, bottom);
    return { x: toLeft ? anchor.x - size.width : anchor.x, y, ...size };
  }
  const toTop = p.y < anchor.y;
  const size = fitRatio(Math.abs(p.y - anchor.y) * ratio, ratio, {
    width: bounds.width,
    height: toTop ? anchor.y - bounds.y : bottom - anchor.y,
  });
  const x = centredSpan(start.x + start.width / 2, size.width, bounds.x, right);
  return { x, y: toTop ? anchor.y - size.height : anchor.y, ...size };
}

function resized(start: Box, handle: Handle, p: Pt, keepRatio: boolean, bounds: Box): Box {
  const side = directions(handle);
  const anchor = {
    x: side.x < 0 ? start.x + start.width : start.x,
    y: side.y < 0 ? start.y + start.height : start.y,
  };
  if (keepRatio) {
    if (side.x !== 0 && side.y !== 0) {
      return ratioCorner(anchor, p, start.width / start.height, side, bounds);
    }
    return ratioEdge(start, anchor, p, side.x !== 0 ? 'x' : 'y', bounds);
  }
  const box = normalizeBox(anchor, p);
  return {
    x: side.x === 0 ? start.x : box.x,
    y: side.y === 0 ? start.y : box.y,
    width: side.x === 0 ? start.width : box.width,
    height: side.y === 0 ? start.height : box.height,
  };
}

export function moveWithin(rect: Box, origin: Pt, bounds: Box): Box {
  const at = clampPt(origin, {
    x: bounds.x,
    y: bounds.y,
    width: Math.max(0, bounds.width - rect.width),
    height: Math.max(0, bounds.height - rect.height),
  });
  return { ...rect, ...at };
}

export function selMove(s: SelState, p: Pt, m: Modifiers, bounds: Box): SelState {
  if (s.phase === 'creating' && s.anchor) {
    const anchor = clampPt(s.anchor, bounds);
    const to = clampPt(p, bounds);
    const rect = m.shift
      ? ratioCorner(anchor, to, 1, { x: 1, y: 1 }, bounds)
      : normalizeBox(anchor, to);
    return { ...s, rect };
  }
  if (s.phase === 'resizing' && s.start && s.handle && s.grab) {
    const edge = clampPt({ x: p.x - s.grab.x, y: p.y - s.grab.y }, bounds);
    return { ...s, rect: resized(s.start, s.handle, edge, m.shift, bounds) };
  }
  if (s.phase === 'moving' && s.start && s.grab) {
    const origin = { x: p.x - s.grab.x, y: p.y - s.grab.y };
    return { ...s, rect: moveWithin(s.start, origin, bounds) };
  }
  return s;
}

export function selUp(
  s: SelState,
  p: Pt,
  m: Modifiers,
  bounds: Box,
): { state: SelState; cancelled: boolean } {
  if (s.phase === 'idle' || s.phase === 'selected') return { state: s, cancelled: false };
  const rect = selMove(s, p, m, bounds).rect;
  if (!rect || Math.min(rect.width, rect.height) < MIN_SELECTION_PX) {
    return { state: initialSel, cancelled: true };
  }
  return { state: { ...initialSel, phase: 'selected', rect }, cancelled: false };
}

export function isClick(from: Pt, to: Pt): boolean {
  const moved = Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y));
  return moved < MIN_SELECTION_PX - ROUNDING_NOISE_PX;
}

export function clearSel(): SelState {
  return initialSel;
}
