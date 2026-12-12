import type { CSSProperties } from 'vue';
import type { Box } from '../../../annotation';
import { pxStyle } from '../../../annotation-ui/placement';

export const LINE_WIDTH = '1.5px';
export const ACCENT = 'var(--color-accent)';

function surrounding(rect: Box, monitor: Box): Box[] {
  const right = rect.x + rect.width;
  const bottom = rect.y + rect.height;
  const monitorRight = monitor.x + monitor.width;
  const monitorBottom = monitor.y + monitor.height;
  return [
    { x: monitor.x, y: monitor.y, width: monitor.width, height: rect.y - monitor.y },
    { x: monitor.x, y: rect.y, width: rect.x - monitor.x, height: rect.height },
    { x: right, y: rect.y, width: monitorRight - right, height: rect.height },
    { x: monitor.x, y: bottom, width: monitor.width, height: monitorBottom - bottom },
  ];
}

export function scrimStyles(rect: Box | null, monitor: Box): CSSProperties[] {
  const boxes = rect ? surrounding(rect, monitor) : [monitor];
  return boxes.map((box) => ({ ...pxStyle(box, box), background: 'var(--scrim)' }));
}

export function outlineStyle(rect: Box): CSSProperties {
  return {
    ...pxStyle(rect, rect),
    outlineWidth: LINE_WIDTH,
    outlineStyle: 'solid',
    outlineColor: ACCENT,
  };
}
