import { onBeforeUnmount, onMounted } from 'vue';

export interface PressPoint {
  readonly x: number;
  readonly y: number;
}

export interface PressDragBindings {
  press: (event: PointerEvent) => void;
  release: () => void;
}

const DRAG_PX = 4;
const PRIMARY_BUTTON = 1;

export function usePressDrag(start: (at: PressPoint) => void): PressDragBindings {
  let pressed: PressPoint | null = null;

  function press(event: PointerEvent): void {
    pressed = event.button === 0 ? { x: event.clientX, y: event.clientY } : null;
  }

  function release(): void {
    pressed = null;
  }

  function move(event: PointerEvent): void {
    if (!(event.buttons & PRIMARY_BUTTON)) release();
    if (!pressed) return;
    const at = pressed;
    if (Math.hypot(event.clientX - at.x, event.clientY - at.y) < DRAG_PX) return;
    release();
    start(at);
  }

  onMounted(() => {
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', release);
    window.addEventListener('pointercancel', release);
  });
  onBeforeUnmount(() => {
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', release);
    window.removeEventListener('pointercancel', release);
  });

  return { press, release };
}
