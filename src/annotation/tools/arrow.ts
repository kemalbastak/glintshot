import { STROKE_PX, arrowHeadSize } from '../style';
import type { Modifiers, Pt, ShapeDraft } from '../types';
import { DragTool, type Captured } from './drag';
import { lineEnd } from './line';

export class ArrowTool extends DragTool {
  readonly id = 'arrow' as const;

  protected draft(a: Pt, b: Pt, m: Modifiers, c: Captured): ShapeDraft | null {
    const end = lineEnd(a, b, m);
    if (!end) return null;
    const strokeWidth = STROKE_PX[c.style.stroke];
    return {
      kind: 'arrow',
      a,
      b: end,
      color: c.style.color,
      strokeWidth,
      headSize: arrowHeadSize(strokeWidth),
    };
  }
}
