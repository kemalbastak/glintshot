import {
  HANDLES,
  clampPt,
  containsPt,
  directions,
  handlePoint,
  moveWithin,
  normalizeBox,
  ratioCorner,
  resizeFree,
  resizeKeepingRatio,
  type Box,
  type Direction,
  type Handle,
  type Modifiers,
  type Pt,
} from '../annotation';

export { HANDLES, handlePoint, moveWithin, type Handle };

export const handleCursors: Readonly<Record<Handle, string>> = {
  nw: 'nwse-resize',
  se: 'nwse-resize',
  ne: 'nesw-resize',
  sw: 'nesw-resize',
  n: 'ns-resize',
  s: 'ns-resize',
  e: 'ew-resize',
  w: 'ew-resize',
};

export type Hit = { kind: 'handle'; handle: Handle } | { kind: 'inside' } | { kind: 'outside' };

export interface SelState {
  phase: 'idle' | 'creating' | 'selected' | 'resizing' | 'moving';
  rect: Box | null;
  anchor: Pt | null;
  handle: Handle | null;
  grab: Pt | null;
  start: Box | null;
}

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
  return { kind: containsPt(rect, p) ? 'inside' : 'outside' };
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
    const rect = m.shift
      ? resizeKeepingRatio(s.start, s.handle, edge, bounds)
      : resizeFree(s.start, s.handle, edge);
    return { ...s, rect };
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
