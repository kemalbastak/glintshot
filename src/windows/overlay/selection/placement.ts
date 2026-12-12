import type { Box, Pt } from '../../../annotation';
import { clampStart, type Size } from '../../../annotation-ui/placement';

const SIZE_LABEL_GAP = 6;
const SIZE_LABEL_MIN_ROOM = 4;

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
