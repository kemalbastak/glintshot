import { clampCrop, type Box, type Modifiers, type Pt } from '../../annotation';
import {
  handleCursors,
  hitTest,
  initialSel,
  selDown,
  selMove,
  selUp,
  type Hit,
  type SelState,
} from '../../annotation-ui/selection-machine';

const HANDLE_TARGET_CSS_PX = 36;

function shown(rect: Box): SelState {
  return { ...initialSel, phase: 'selected', rect };
}

export class CropRect {
  private readonly bounds: Box;
  private rect: Box;
  private state: SelState;

  constructor(bounds: Box) {
    this.bounds = bounds;
    this.rect = bounds;
    this.state = shown(bounds);
  }

  get box(): Box {
    return this.state.rect ?? this.rect;
  }

  get tooSmall(): boolean {
    return clampCrop(this.box, this.bounds) === null;
  }

  cursor(p: Pt, zoom: number): string {
    const hit = this.hit(p, zoom);
    if (hit.kind === 'handle') return handleCursors[hit.handle];
    return hit.kind === 'inside' ? 'move' : 'crosshair';
  }

  down(p: Pt, zoom: number): void {
    this.state = selDown(this.state, p, this.hit(p, zoom));
  }

  move(p: Pt, m: Modifiers): void {
    this.state = selMove(this.state, p, m, this.bounds);
  }

  up(p: Pt, m: Modifiers): void {
    const { state } = selUp(this.state, p, m, this.bounds);
    if (state.rect) this.rect = state.rect;
    this.cancel();
  }

  cancel(): void {
    this.state = shown(this.rect);
  }

  private hit(p: Pt, zoom: number): Hit {
    const reach = HANDLE_TARGET_CSS_PX / zoom;
    const hit = hitTest(this.state, p, { size: reach, maxReachInside: reach }, this.bounds);
    const { width, height } = this.box;
    const isWhole = width === this.bounds.width && height === this.bounds.height;
    return hit.kind === 'inside' && isWhole ? { kind: 'outside' } : hit;
  }
}
