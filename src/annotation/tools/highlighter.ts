import { HIGHLIGHTER, STROKE_PX } from '../style';
import { FreehandTool, type Captured } from './drag';

export class HighlighterTool extends FreehandTool {
  readonly id = 'highlighter' as const;

  protected width(c: Captured): number {
    return STROKE_PX[c.style.stroke] * HIGHLIGHTER.widthFactor;
  }
}
