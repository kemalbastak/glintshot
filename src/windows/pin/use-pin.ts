import {
  computed,
  onBeforeUnmount,
  onMounted,
  shallowRef,
  type ComputedRef,
  type Ref,
  type ShallowRef,
} from 'vue';
import { pressesLetter } from '../../annotation-ui/keys';
import { Pinch } from '../../annotation-ui/pinch';
import { wheelPan, wheelZoomFactor } from '../../annotation-ui/wheel';
import { invokeCommand } from '../../ipc/commands';
import { internalError, reportError, toGlintError, type GlintError } from '../../ipc/errors';
import type { PinAction, PinView } from '../../ipc/types';

interface ClientPoint {
  readonly clientX: number;
  readonly clientY: number;
}

interface Anchor {
  anchorX: number;
  anchorY: number;
}

interface ImageSize {
  readonly width: string;
  readonly height: string;
}

export interface PinBindings {
  view: ShallowRef<PinView | null>;
  failure: ShallowRef<GlintError | null>;
  size: ComputedRef<ImageSize>;
  opacity: ShallowRef<number>;
  imageFailed: () => void;
  wheel: (event: WheelEvent) => void;
  pointerDown: (event: PointerEvent) => void;
  pointerMove: (event: PointerEvent) => void;
  pointerReleased: () => void;
  openMenu: () => void;
  act: (action: PinAction) => void;
}

const WINDOW_SIZE: ImageSize = { width: '100%', height: '100%' };
const DRAG_PX = 3;
const MIN_OPACITY = 10;
const MAX_OPACITY = 100;
const OPACITY_STEP = 5;
const OPACITY_STEP_PX = 15;
const PRIMARY_BUTTON = 1;
const CLOSE_LETTER = 'W';

function within(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function anchorAt({ clientX, clientY }: ClientPoint): Anchor {
  return {
    anchorX: within(clientX / innerWidth, 0, 1),
    anchorY: within(clientY / innerHeight, 0, 1),
  };
}

function report(error: unknown): GlintError {
  const glintError = toGlintError(error);
  reportError('pin', glintError);
  return glintError;
}

function closes(event: KeyboardEvent): boolean {
  if (event.key === 'Escape') return true;
  const { metaKey, ctrlKey, altKey, shiftKey } = event;
  return metaKey !== ctrlKey && !altKey && !shiftKey && pressesLetter(event, CLOSE_LETTER);
}

class PinZoom {
  private confirmed: number;
  private wanted: number;
  private waiting: Anchor | null = null;
  private sending = false;

  constructor(
    private readonly pin: PinView,
    private readonly shown: (scale: number | null) => void,
  ) {
    this.confirmed = pin.scale;
    this.wanted = pin.scale;
    shown(pin.scale);
  }

  by(factor: number, at: ClientPoint): void {
    const scale = within(this.wanted * factor, this.pin.minScale, this.pin.maxScale);
    if (scale === this.wanted) return;
    this.wanted = scale;
    this.waiting = anchorAt(at);
    if (!this.sending) void this.send();
  }

  private async send(): Promise<void> {
    this.sending = true;
    this.shown(null);
    try {
      while (this.waiting) {
        const anchor = this.waiting;
        this.waiting = null;
        const { scale } = await invokeCommand('pin_zoom', { scale: this.wanted, ...anchor });
        this.confirmed = scale;
      }
    } catch (error) {
      this.waiting = null;
      report(error);
    } finally {
      this.wanted = this.confirmed;
      this.sending = false;
      this.shown(this.confirmed);
    }
  }
}

export function usePin(root: Readonly<Ref<HTMLElement | null>>): PinBindings {
  const view = shallowRef<PinView | null>(null);
  const failure = shallowRef<GlintError | null>(null);
  const opacity = shallowRef(MAX_OPACITY);
  const settledScale = shallowRef<number | null>(null);
  const size = computed(() => {
    const pin = view.value;
    const scale = settledScale.value;
    if (!pin || scale === null) return WINDOW_SIZE;
    return { width: `${pin.logicalWidth * scale}px`, height: `${pin.logicalHeight * scale}px` };
  });
  const running = new Set<PinAction>();
  let zoom: PinZoom | null = null;
  let pressed: ClientPoint | null = null;
  let scrolled = 0;

  const pinch = new Pinch((factor, at) => zoom?.by(factor, at));

  async function open(): Promise<void> {
    try {
      const pin = await invokeCommand('pin_open', {});
      zoom = new PinZoom(pin, (scale) => {
        settledScale.value = scale;
      });
      view.value = pin;
    } catch (error) {
      failure.value = report(error);
    }
  }

  function imageFailed(): void {
    failure.value = report(internalError());
  }

  function fade(event: WheelEvent): void {
    scrolled += within(wheelPan(event).y, -OPACITY_STEP_PX, OPACITY_STEP_PX);
    if (Math.abs(scrolled) < OPACITY_STEP_PX) return;
    const direction = Math.sign(scrolled);
    scrolled -= direction * OPACITY_STEP_PX;
    opacity.value = within(opacity.value + direction * OPACITY_STEP, MIN_OPACITY, MAX_OPACITY);
  }

  function wheel(event: WheelEvent): void {
    if (event.altKey) fade(event);
    else if (!pinch.active) zoom?.by(wheelZoomFactor(event), event);
  }

  function pointerDown(event: PointerEvent): void {
    pressed = event.button === 0 ? event : null;
  }

  function pointerReleased(): void {
    pressed = null;
  }

  function pointerMove(event: PointerEvent): void {
    if (!(event.buttons & PRIMARY_BUTTON)) pressed = null;
    if (!pressed) return;
    const { clientX, clientY } = pressed;
    if (Math.hypot(event.clientX - clientX, event.clientY - clientY) <= DRAG_PX) return;
    pressed = null;
    invokeCommand('pin_drag_start', {}).catch(report);
  }

  function openMenu(): void {
    invokeCommand('pin_menu', {}).catch(report);
  }

  function act(action: PinAction): void {
    if (running.has(action)) return;
    running.add(action);
    invokeCommand('pin_action', { action })
      .catch(report)
      .finally(() => running.delete(action));
  }

  function keyDown(event: KeyboardEvent): void {
    if (!closes(event)) return;
    event.preventDefault();
    act('close');
  }

  onMounted(() => {
    window.addEventListener('keydown', keyDown);
    if (root.value) pinch.listen(root.value);
    void open();
  });
  onBeforeUnmount(() => window.removeEventListener('keydown', keyDown));

  return {
    view,
    failure,
    size,
    opacity,
    imageFailed,
    wheel,
    pointerDown,
    pointerMove,
    pointerReleased,
    openMenu,
    act,
  };
}
