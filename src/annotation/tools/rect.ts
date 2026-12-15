import { normalizeBox, squareBox } from '../geometry';
import { strokePx } from '../style';
import type { Modifiers, Pt, ShapeDraft } from '../types';
import { DragTool, type Captured } from './drag';

export class RectTool extends DragTool {
  readonly id = 'rect' as const;

  protected draft(a: Pt, b: Pt, m: Modifiers, c: Captured): ShapeDraft | null {
    const box = m.shift ? squareBox(a, b) : normalizeBox(a, b);
    if (box.width < 1 || box.height < 1) return null;
    return {
      kind: 'rect',
      box,
      color: c.style.color,
      strokeWidth: strokePx(c.style.stroke, c.scale),
    };
  }
}
