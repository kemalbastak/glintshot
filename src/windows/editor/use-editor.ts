import { onBeforeUnmount, onMounted, onScopeDispose, shallowRef, type ShallowRef } from 'vue';
import type { Box } from '../../annotation';
import { isTextField } from '../../annotation-ui/keys';
import type { CanvasSize, EditorSession, EditorState } from './session';

export function useEditor(session: EditorSession): ShallowRef<EditorState> {
  const state = shallowRef(session.view);
  onScopeDispose(
    session.subscribe((next) => {
      state.value = next;
    }),
  );
  return state;
}

export function useWindowBox(): ShallowRef<Box> {
  const measure = (): Box => ({ x: 0, y: 0, width: innerWidth, height: innerHeight });
  const box = shallowRef(measure());
  const update = (): void => {
    box.value = measure();
  };
  onMounted(() => window.addEventListener('resize', update));
  onBeforeUnmount(() => window.removeEventListener('resize', update));
  return box;
}

export function useCanvasSize(
  element: Readonly<ShallowRef<HTMLElement | null>>,
  onSize: (size: CanvasSize) => void,
): void {
  let density: MediaQueryList | null = null;

  const measure = (): void => {
    const { clientWidth = 0, clientHeight = 0 } = element.value ?? {};
    if (clientWidth === 0 || clientHeight === 0) return;
    onSize({ width: clientWidth, height: clientHeight, pixelRatio: devicePixelRatio });
  };
  const observer = new ResizeObserver(measure);

  function watchDensity(): void {
    density?.removeEventListener('change', densityChanged);
    density = matchMedia(`(resolution: ${devicePixelRatio}dppx)`);
    density.addEventListener('change', densityChanged);
  }

  function densityChanged(): void {
    watchDensity();
    measure();
  }

  onMounted(() => {
    measure();
    watchDensity();
    if (element.value) observer.observe(element.value);
  });
  onBeforeUnmount(() => {
    observer.disconnect();
    density?.removeEventListener('change', densityChanged);
  });
}

export function useEditorKeys(session: EditorSession): void {
  const fromTextField = (event: KeyboardEvent): void => {
    if (isTextField(event.target)) session.keyDown(event);
  };
  const fromElsewhere = (event: KeyboardEvent): void => {
    if (!isTextField(event.target)) session.keyDown(event);
  };
  const released = (event: KeyboardEvent): void => session.keyUp(event);
  const focusLost = (): void => session.releaseSpace();

  onMounted(() => {
    window.addEventListener('keydown', fromTextField, true);
    window.addEventListener('keydown', fromElsewhere);
    window.addEventListener('keyup', released);
    window.addEventListener('blur', focusLost);
  });
  onBeforeUnmount(() => {
    window.removeEventListener('keydown', fromTextField, true);
    window.removeEventListener('keydown', fromElsewhere);
    window.removeEventListener('keyup', released);
    window.removeEventListener('blur', focusLost);
  });
}
