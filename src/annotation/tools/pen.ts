import { strokePx } from '../style';
import { FreehandTool, type Captured } from './drag';

export class PenTool extends FreehandTool {
  readonly id = 'pen' as const;

  protected width(c: Captured): number {
    return strokePx(c.style.stroke, c.scale);
  }
}
