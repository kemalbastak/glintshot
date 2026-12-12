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
import type { GlintError } from '../../ipc/errors';
import type { OverlayMode } from '../../ipc/types';
import type { OverlayCapture, OverlaySession } from './session';
import type { Size } from './selection/placement';
import type { SelState } from './selection/selection-machine';

export type OverlayPhase = 'selecting' | 'selected';

export interface OverlayBindings {
  capture: ShallowRef<OverlayCapture | null>;
  snapshot: ShallowRef<EngineSnapshot>;
  selection: ShallowRef<SelState>;
  pointer: ShallowRef<Pt | null>;
  error: ShallowRef<GlintError | null>;
  mode: ShallowRef<OverlayMode>;
  hoveredWindow: ShallowRef<Box | null>;
  phase: ComputedRef<OverlayPhase>;
}

export function useOverlay(session: OverlaySession): OverlayBindings {
  const { view } = session;
  const capture = shallowRef(view.capture);
  const snapshot = shallowRef(view.snapshot);
  const selection = shallowRef(view.selection);
  const pointer = shallowRef(view.pointer);
  const error = shallowRef(view.error);
  const mode = shallowRef(view.mode);
  const hoveredWindow = shallowRef(view.hoveredWindow);
  const unsubscribe = session.subscribe((next) => {
    capture.value = next.capture;
    snapshot.value = next.snapshot;
    selection.value = next.selection;
    pointer.value = next.pointer;
    error.value = next.error;
    mode.value = next.mode;
    hoveredWindow.value = next.hoveredWindow;
  });
  onScopeDispose(unsubscribe);
  const phase = computed<OverlayPhase>(() => {
    const { phase: current } = selection.value;
    return current === 'idle' || current === 'creating' ? 'selecting' : 'selected';
  });
  return { capture, snapshot, selection, pointer, error, mode, hoveredWindow, phase };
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

export function pxStyle(position: Pt, size?: Size): Record<string, string> {
  return {
    left: `${position.x}px`,
    top: `${position.y}px`,
    ...(size && { width: `${size.width}px`, height: `${size.height}px` }),
  };
}
