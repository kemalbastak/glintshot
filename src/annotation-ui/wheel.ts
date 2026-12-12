import type { Pt } from '../annotation';

export interface WheelLike {
  deltaX: number;
  deltaY: number;
  deltaMode: number;
}

const LINE_PX = 16;
const MAX_NOTCH_PX = 30;
const ZOOM_PER_PX = 0.01;

export function wheelPan({ deltaX, deltaY, deltaMode }: WheelLike): Pt {
  const unit = deltaMode === 0 ? 1 : LINE_PX;
  return { x: 0 - deltaX * unit, y: 0 - deltaY * unit };
}

export function wheelZoomFactor(wheel: WheelLike): number {
  const notch = Math.min(MAX_NOTCH_PX, Math.max(-MAX_NOTCH_PX, wheelPan(wheel).y));
  return Math.exp(notch * ZOOM_PER_PX);
}
