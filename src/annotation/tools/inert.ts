import type { ToolId } from '../types';
import { NONE } from './drag';
import type { ToolController, ToolOutcome } from './tool';

export class InertTool implements ToolController {
  readonly id: ToolId;

  constructor(id: ToolId) {
    this.id = id;
  }

  down(): ToolOutcome {
    return NONE;
  }

  move(): ToolOutcome {
    return NONE;
  }

  up(): ToolOutcome {
    return NONE;
  }

  cancel(): void {}
}
