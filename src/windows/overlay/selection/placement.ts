import type { Box, Pt } from '../../../annotation';

export interface Size {
  width: number;
  height: number;
}

export interface Placed {
  x: number;
  y: number;
  placement: 'below' | 'above' | 'inside';
}

const SIZE_LABEL_GAP = 6;
const SIZE_LABEL_MIN_ROOM = 4;

function clampStart(start: number, length: number, from: number, extent: number): number {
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

export function placeSizeLabel(
  sel: Box,
  size: Size,
  monitor: Box,
): { x: number; y: number; inside: boolean } {
  const inside = sel.y - monitor.y < size.height + SIZE_LABEL_MIN_ROOM;
  const left = inside ? sel.x + SIZE_LABEL_GAP : sel.x;
  return {
    x: clampStart(left, size.width, monitor.x, monitor.width),
    y: inside ? sel.y + SIZE_LABEL_GAP : Math.max(monitor.y, sel.y - size.height - SIZE_LABEL_GAP),
    inside,
  };
}

function besideCursor(
  cursor: number,
  length: number,
  from: number,
  extent: number,
  offset: number,
): number {
  const after = cursor + offset;
  const start = after + length <= from + extent ? after : cursor - offset - length;
  return clampStart(start, length, from, extent);
}

export function placeLoupe(cursor: Pt, size: Size, monitor: Box, offset = 20): Pt {
  return {
    x: besideCursor(cursor.x, size.width, monitor.x, monitor.width, offset),
    y: besideCursor(cursor.y, size.height, monitor.y, monitor.height, offset),
  };
}

export function sizeLabelValues(sel: Box): { w: number; h: number } {
  return { w: Math.round(sel.width), h: Math.round(sel.height) };
}

function cssLength(logical: number, scale: number): number {
  const physical = Math.round(logical * scale);
  const css = physical / scale;
  return css * scale < physical ? css * (1 + Number.EPSILON) : css;
}

export interface StageGeometry {
  cssWidth: number;
  cssHeight: number;
  pixelRatio: number;
  contentScale: number;
}

export function stageGeometry(m: {
  logicalWidth: number;
  logicalHeight: number;
  scale: number;
}): StageGeometry {
  if (!(m.scale > 0)) throw new RangeError(`scale ${m.scale}`);
  return {
    cssWidth: cssLength(m.logicalWidth, m.scale),
    cssHeight: cssLength(m.logicalHeight, m.scale),
    pixelRatio: m.scale,
    contentScale: 1 / m.scale,
  };
}
