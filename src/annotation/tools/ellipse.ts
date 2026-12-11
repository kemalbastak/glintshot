import { normalizeBox, squareBox } from '../geometry';
import { STROKE_PX } from '../style';
import type { Modifiers, Pt, ShapeDraft } from '../types';
import { DragTool, type Captured } from './drag';

export class EllipseTool extends DragTool {
  readonly id = 'ellipse' as const;

  protected draft(a: Pt, b: Pt, m: Modifiers, c: Captured): ShapeDraft | null {
    const box = m.shift ? squareBox(a, b) : normalizeBox(a, b);
    if (box.width < 1 || box.height < 1) return null;
    return { kind: 'ellipse', box, color: c.style.color, strokeWidth: STROKE_PX[c.style.stroke] };
  }
}
