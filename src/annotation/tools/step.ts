import { clampPt } from '../geometry';
import { stepRadius } from '../style';
import type { Modifiers, Pt } from '../types';
import { NONE } from './drag';
import type { ToolContext, ToolController, ToolOutcome } from './tool';

export class StepTool implements ToolController {
  readonly id = 'step' as const;

  down(p: Pt, _m: Modifiers, ctx: ToolContext): ToolOutcome {
    return {
      kind: 'commit',
      draft: {
        kind: 'step',
        center: clampPt(p, ctx.bounds),
        color: ctx.style.color,
        radius: stepRadius(ctx.scale),
      },
    };
  }

  move(): ToolOutcome {
    return NONE;
  }

  up(): ToolOutcome {
    return NONE;
  }

  cancel(): void {}
}
