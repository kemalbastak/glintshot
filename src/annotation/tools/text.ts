import { clampPt } from '../geometry';
import type { Modifiers, Pt } from '../types';
import { NONE } from './drag';
import type { ToolContext, ToolController, ToolOutcome } from './tool';

export class TextTool implements ToolController {
  readonly id = 'text' as const;

  down(p: Pt, _m: Modifiers, ctx: ToolContext): ToolOutcome {
    return { kind: 'edit-text', at: clampPt(p, ctx.bounds) };
  }

  move(): ToolOutcome {
    return NONE;
  }

  up(): ToolOutcome {
    return NONE;
  }

  cancel(): void {}
}
