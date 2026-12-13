import type { Box, Pt } from './types';

export function normalizeBox(a: Pt, b: Pt): Box {
  return {
    x: Math.min(a.x, b.x),
    y: Math.min(a.y, b.y),
    width: Math.abs(b.x - a.x),
    height: Math.abs(b.y - a.y),
  };
}

export function squareBox(a: Pt, b: Pt): Box {
  const side = Math.max(Math.abs(b.x - a.x), Math.abs(b.y - a.y));
  return {
    x: b.x < a.x ? a.x - side : a.x,
    y: b.y < a.y ? a.y - side : a.y,
    width: side,
    height: side,
  };
}

export function snapAngle(a: Pt, b: Pt, stepRad: number): Pt {
  const length = Math.hypot(b.x - a.x, b.y - a.y);
  const angle = Math.round(Math.atan2(b.y - a.y, b.x - a.x) / stepRad) * stepRad;
  return { x: a.x + length * Math.cos(angle), y: a.y + length * Math.sin(angle) };
}

export function clampPt(p: Pt, bounds: Box): Pt {
  return {
    x: Math.min(bounds.x + bounds.width, Math.max(bounds.x, p.x)),
    y: Math.min(bounds.y + bounds.height, Math.max(bounds.y, p.y)),
  };
}

export function containsPt(box: Box, p: Pt): boolean {
  return p.x >= box.x && p.y >= box.y && p.x <= box.x + box.width && p.y <= box.y + box.height;
}

export function isFiniteBox({ x, y, width, height }: Box): boolean {
  return [x, y, width, height].every(Number.isFinite);
}

export function sameBox(a: Box, b: Box): boolean {
  return a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;
}

export function intersect(a: Box, b: Box): Box | null {
  const x = Math.max(a.x, b.x);
  const y = Math.max(a.y, b.y);
  const right = Math.min(a.x + a.width, b.x + b.width);
  const bottom = Math.min(a.y + a.height, b.y + b.height);
  if (right <= x || bottom <= y) return null;
  return { x, y, width: right - x, height: bottom - y };
}

export function without(a: Box, b: Box | null): Box[] {
  const hole = b && intersect(a, b);
  if (!hole) return [a];
  const right = hole.x + hole.width;
  const bottom = hole.y + hole.height;
  return [
    { ...a, height: hole.y - a.y },
    { ...a, y: bottom, height: a.y + a.height - bottom },
    { ...hole, x: a.x, width: hole.x - a.x },
    { ...hole, x: right, width: a.x + a.width - right },
  ].filter(({ width, height }) => width > 0 && height > 0);
}

export function roundBox(b: Box): Box {
  const x = Math.round(b.x);
  const y = Math.round(b.y);
  return { x, y, width: Math.round(b.x + b.width) - x, height: Math.round(b.y + b.height) - y };
}
