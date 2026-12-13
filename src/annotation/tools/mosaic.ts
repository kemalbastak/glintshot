import { normalizeBox, roundBox } from '../geometry';
import { mosaicBlock } from '../style';
import type { Modifiers, Pt, ShapeDraft } from '../types';
import { DragTool, type Captured } from './drag';

export class MosaicTool extends DragTool {
  readonly id = 'mosaic' as const;

  protected draft(a: Pt, b: Pt, _m: Modifiers, c: Captured): ShapeDraft | null {
    const box = roundBox(normalizeBox(a, b));
    if (box.width < 1 || box.height < 1) return null;
    const { mosaicIntensity, mosaicMode: mode, color } = c.style;
    const block = mosaicBlock(mosaicIntensity, c.scale);
    return {
      kind: 'mosaic',
      box,
      block,
      ...(mode && { mode }),
      ...(mode === 'solid' && { color }),
    };
  }
}
