import type { Box, Pt } from '../annotation';

export interface Size {
  width: number;
  height: number;
}

export interface Placed {
  x: number;
  y: number;
  placement: 'below' | 'above' | 'inside';
}

export function clampStart(start: number, length: number, from: number, extent: number): number {
  return Math.max(from, Math.min(start, from + extent - length));
}

export function placeToolbar(sel: Box, size: Size, monitor: Box, gap = 8): Placed {
  const x = clampStart(sel.x + (sel.width - size.width) / 2, size.width, monitor.x, monitor.width);
  const selBottom = sel.y + sel.height;
  const below = selBottom + gap;
  if (below + size.height <= monitor.y + monitor.height) return { x, y: below, placement: 'below' };
  const above = sel.y - gap - size.height;
  if (above >= monitor.y) return { x, y: above, placement: 'above' };
  const inside = selBottom - gap - size.height;
  return {
    x,
    y: clampStart(inside, size.height, monitor.y, monitor.height),
    placement: 'inside',
  };
}

export function sizeLabelValues(sel: Box): { w: number; h: number } {
  return { w: Math.round(sel.width), h: Math.round(sel.height) };
}

export function pxStyle(position: Pt, size?: Size): Record<string, string> {
  return {
    left: `${position.x}px`,
    top: `${position.y}px`,
    ...(size && { width: `${size.width}px`, height: `${size.height}px` }),
  };
}
