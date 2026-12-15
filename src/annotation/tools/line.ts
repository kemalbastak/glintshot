import { snapAngle } from '../geometry';
import { strokePx } from '../style';
import type { Modifiers, Pt, ShapeDraft } from '../types';
import { DragTool, type Captured } from './drag';

export const SNAP_STEP_RAD = Math.PI / 12;

export function lineEnd(a: Pt, b: Pt, m: Modifiers): Pt | null {
  const end = m.shift ? snapAngle(a, b, SNAP_STEP_RAD) : b;
  return Math.hypot(end.x - a.x, end.y - a.y) < 1 ? null : end;
}

export class LineTool extends DragTool {
  readonly id = 'line' as const;

  protected draft(a: Pt, b: Pt, m: Modifiers, c: Captured): ShapeDraft | null {
    const end = lineEnd(a, b, m);
    if (!end) return null;
    return {
      kind: 'line',
      a,
      b: end,
      color: c.style.color,
      strokeWidth: strokePx(c.style.stroke, c.scale),
    };
  }
}
