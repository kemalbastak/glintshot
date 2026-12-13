import { DEFAULT_BEND } from '../arrow';
import { STROKE_PX, arrowHeadSize } from '../style';
import type { Modifiers, Pt, ShapeDraft } from '../types';
import { DragTool, type Captured } from './drag';
import { lineEnd } from './line';

const MIN_CURVE_PX = 2;

export class ArrowTool extends DragTool {
  readonly id = 'arrow' as const;

  protected draft(a: Pt, b: Pt, m: Modifiers, c: Captured): ShapeDraft | null {
    const end = lineEnd(a, b, m);
    const { arrowStyle: style } = c.style;
    if (!end) return null;
    if (style === 'curved' && Math.hypot(end.x - a.x, end.y - a.y) < MIN_CURVE_PX) return null;
    const strokeWidth = STROKE_PX[c.style.stroke];
    return {
      kind: 'arrow',
      a,
      b: end,
      color: c.style.color,
      strokeWidth,
      headSize: arrowHeadSize(strokeWidth),
      ...(style && { style, bend: DEFAULT_BEND }),
    };
  }
}
