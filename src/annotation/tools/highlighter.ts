import { highlighterPx } from '../style';
import { FreehandTool, type Captured } from './drag';

export class HighlighterTool extends FreehandTool {
  readonly id = 'highlighter' as const;

  protected width(c: Captured): number {
    return highlighterPx(c.style.stroke, c.scale);
  }
}
