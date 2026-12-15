import {
  computed,
  onMounted,
  onScopeDispose,
  onUpdated,
  shallowRef,
  type ComputedRef,
  type Ref,
  type ShallowRef,
} from 'vue';
import type { Box, EngineSnapshot, Pt } from '../../annotation';
import type { Size } from '../../annotation-ui/placement';
import type { SelState } from '../../annotation-ui/selection-machine';
import type { GlintError } from '../../ipc/errors';
import type { CaptureIntent } from '../../ipc/types';
import type { KeyboardView, OverlayCapture, OverlaySession, ReadingPlace } from './session';

export type OverlayPhase = 'selecting' | 'selected';

export interface OverlayBindings {
  capture: ShallowRef<OverlayCapture | null>;
  snapshot: ShallowRef<EngineSnapshot>;
  selection: ShallowRef<SelState>;
  pointer: ShallowRef<Pt | null>;
  error: ShallowRef<GlintError | null>;
  intent: ShallowRef<CaptureIntent>;
  reading: ShallowRef<ReadingPlace | null>;
  hoveredWindow: ShallowRef<Box | null>;
  keyboard: ShallowRef<KeyboardView | null>;
  phase: ComputedRef<OverlayPhase>;
}

export function useOverlay(session: OverlaySession): OverlayBindings {
  const { view } = session;
  const capture = shallowRef(view.capture);
  const snapshot = shallowRef(view.snapshot);
  const selection = shallowRef(view.selection);
  const pointer = shallowRef(view.pointer);
  const error = shallowRef(view.error);
  const intent = shallowRef(view.intent);
  const reading = shallowRef(view.reading);
  const hoveredWindow = shallowRef(view.hoveredWindow);
  const keyboard = shallowRef(view.keyboard);
  const unsubscribe = session.subscribe((next) => {
    capture.value = next.capture;
    snapshot.value = next.snapshot;
    selection.value = next.selection;
    pointer.value = next.pointer;
    error.value = next.error;
    intent.value = next.intent;
    reading.value = next.reading;
    hoveredWindow.value = next.hoveredWindow;
    keyboard.value = next.keyboard;
  });
  onScopeDispose(unsubscribe);
  const phase = computed<OverlayPhase>(() => {
    const { phase: current } = selection.value;
    return current === 'idle' || current === 'creating' ? 'selecting' : 'selected';
  });
  return {
    capture,
    snapshot,
    selection,
    pointer,
    error,
    intent,
    reading,
    hoveredWindow,
    keyboard,
    phase,
  };
}

export function useElementSize(element: Readonly<Ref<HTMLElement | null>>): ShallowRef<Size> {
  const size = shallowRef<Size>({ width: 0, height: 0 });
  const measure = (): void => {
    const node = element.value;
    if (!node) return;
    const { offsetWidth: width, offsetHeight: height } = node;
    if (width !== size.value.width || height !== size.value.height) size.value = { width, height };
  };
  onMounted(measure);
  onUpdated(measure);
  return size;
}
