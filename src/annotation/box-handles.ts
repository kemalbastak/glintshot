import { clampPt, normalizeBox } from './geometry';
import type { Box, Pt } from './types';

export type Handle = 'nw' | 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w';
export type Direction = -1 | 0 | 1;

export const HANDLES: readonly Handle[] = ['nw', 'ne', 'se', 'sw', 'n', 'e', 's', 'w'];

export function directions(handle: Handle): { x: Direction; y: Direction } {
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

export function anchorOf(rect: Box, handle: Handle): Pt {
  const side = directions(handle);
  return {
    x: side.x < 0 ? rect.x + rect.width : rect.x,
    y: side.y < 0 ? rect.y + rect.height : rect.y,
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

export function ratioCorner(anchor: Pt, p: Pt, ratio: number, outward: Pt, bounds: Box): Box {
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

export function resizeFree(start: Box, handle: Handle, p: Pt): Box {
  const side = directions(handle);
  const box = normalizeBox(anchorOf(start, handle), p);
  return {
    x: side.x === 0 ? start.x : box.x,
    y: side.y === 0 ? start.y : box.y,
    width: side.x === 0 ? start.width : box.width,
    height: side.y === 0 ? start.height : box.height,
  };
}

export function resizeKeepingRatio(start: Box, handle: Handle, p: Pt, bounds: Box): Box {
  const side = directions(handle);
  const anchor = anchorOf(start, handle);
  if (side.x !== 0 && side.y !== 0) {
    return ratioCorner(anchor, p, start.width / start.height, side, bounds);
  }
  return ratioEdge(start, anchor, p, side.x !== 0 ? 'x' : 'y', bounds);
}
