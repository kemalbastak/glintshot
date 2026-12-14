import { nextTick, onMounted, onScopeDispose, shallowRef, type Ref, type ShallowRef } from 'vue';
import { invokeCommand } from '../../ipc/commands';
import { reportError, toGlintError, type GlintError } from '../../ipc/errors';
import type { CommandArgs, ErrorCode, QuickCardView, ToastView } from '../../ipc/types';
import { useEvent } from '../../ipc/use-event';
import { LayoutReporter } from './layout-reporter';
import { PausableTimer } from './pausable-timer';
import type { PressPoint } from './use-press-drag';

export type CardAction = CommandArgs['quick_card_action']['action'];

export interface ToastEntry {
  toast: ToastView;
  error: GlintError | null;
}

export interface QuickCardBindings {
  card: ShallowRef<QuickCardView | null>;
  cardError: ShallowRef<GlintError | null>;
  toasts: ShallowRef<readonly ToastEntry[]>;
  act: (action: CardAction) => Promise<void>;
  dragCard: (at: PressPoint) => Promise<void>;
  hoverCard: (hovering: boolean) => void;
  moveOnCard: () => void;
  hoverToast: (id: number, hovering: boolean) => void;
  dismissToast: (id: number) => void;
  runToastAction: (id: number) => Promise<void>;
}

const TOAST_MS = 8_000;
const ACTION_TOAST_MS = 15_000;
const TOASTED_BY_RUST: ReadonlySet<ErrorCode> = new Set([
  'clipboard-failed',
  'clipboard-busy',
  'save-failed',
  'limit-reached',
]);

const toastKey = (id: number): string => `toast:${id}`;

function report(error: unknown): GlintError {
  const glintError = toGlintError(error);
  reportError('quick-card', glintError);
  return glintError;
}

export function useQuickCard(content: Readonly<Ref<HTMLElement | null>>): QuickCardBindings {
  const card = shallowRef<QuickCardView | null>(null);
  const cardError = shallowRef<GlintError | null>(null);
  const toasts = shallowRef<readonly ToastEntry[]>([]);
  const timers = new Map<number, PausableTimer>();
  const running = new Set<string>();
  let cardHovered = false;
  let hoveredToast: number | null = null;

  const isEmpty = (): boolean => card.value === null && toasts.value.length === 0;

  const layout = new LayoutReporter(
    () => {
      const node = content.value;
      return isEmpty() || !node ? null : { width: node.offsetWidth, height: node.offsetHeight };
    },
    (size) => void invokeCommand('quick_card_layout', { ...size }).catch(report),
    () => void invokeCommand('quick_card_hide', {}).catch(report),
  );

  async function present(): Promise<void> {
    await nextTick();
    layout.present();
  }

  function hoverCard(hovering: boolean): void {
    cardHovered = hovering;
    if (!card.value) return;
    invokeCommand('quick_card_hover', { shotId: card.value.shotId, hovering }).catch(report);
  }

  function moveOnCard(): void {
    if (!cardHovered) hoverCard(true);
  }

  function showCard(view: QuickCardView): void {
    card.value = view;
    cardError.value = null;
    if (cardHovered) hoverCard(true);
    void present();
  }

  function clearCard(): void {
    card.value = null;
    cardError.value = null;
    cardHovered = false;
  }

  function cardHidden(shotId: number): void {
    if (card.value?.shotId !== shotId) return;
    clearCard();
    void present();
  }

  async function act(action: CardAction): Promise<void> {
    const shotId = card.value?.shotId;
    const key = `${shotId}:${action}`;
    if (shotId === undefined || running.has(key)) return;
    running.add(key);
    const isCurrent = (): boolean => card.value?.shotId === shotId;
    const drop = (): void => {
      clearCard();
      void present();
    };
    try {
      const view = await invokeCommand('quick_card_action', { shotId, action });
      if (!isCurrent()) return;
      if (view) {
        card.value = view;
        cardError.value = null;
      } else drop();
    } catch (e) {
      const error = report(e);
      if (!isCurrent()) return;
      if (action === 'close' && error.code === 'not-found') drop();
      else if (!TOASTED_BY_RUST.has(error.code)) cardError.value = error;
    } finally {
      running.delete(key);
    }
  }

  async function dragCard(at: PressPoint): Promise<void> {
    const shotId = card.value?.shotId;
    const key = `${shotId}:drag`;
    if (shotId === undefined || running.has(key)) return;
    running.add(key);
    let error: GlintError | null = null;
    try {
      await invokeCommand('quick_card_drag', { shotId, ...at });
    } catch (e) {
      error = report(e);
    } finally {
      running.delete(key);
    }
    if (card.value?.shotId !== shotId) return;
    cardError.value = error;
    if (!error && cardHovered) hoverCard(false);
  }

  function stopTimer(id: number): void {
    timers.get(id)?.pause();
    timers.delete(id);
  }

  const isShown = (id: number): boolean => toasts.value.some((shown) => shown.toast.id === id);

  function updateTimer(id: number): void {
    if (hoveredToast === id || running.has(toastKey(id))) timers.get(id)?.pause();
    else timers.get(id)?.resume();
  }

  function restartTimer(toast: ToastView): void {
    stopTimer(toast.id);
    const ms = toast.action ? ACTION_TOAST_MS : TOAST_MS;
    timers.set(toast.id, new PausableTimer(ms, () => dismissToast(toast.id)));
    updateTimer(toast.id);
  }

  function showToast(toast: ToastView, error: GlintError | null): void {
    restartTimer(toast);
    const entry: ToastEntry = { toast, error };
    toasts.value = isShown(toast.id)
      ? toasts.value.map((shown) => (shown.toast.id === toast.id ? entry : shown))
      : [...toasts.value, entry];
    void present();
  }

  function removeToast(id: number): void {
    if (!isShown(id)) return;
    stopTimer(id);
    if (hoveredToast === id) hoveredToast = null;
    toasts.value = toasts.value.filter((shown) => shown.toast.id !== id);
    if (isEmpty()) void present();
  }

  function dismissToast(id: number): void {
    removeToast(id);
    invokeCommand('toast_dismiss', { toastId: id }).catch(report);
  }

  function hoverToast(id: number, hovering: boolean): void {
    hoveredToast = hovering ? id : null;
    updateTimer(id);
  }

  async function runToastAction(id: number): Promise<void> {
    const toast = toasts.value.find((shown) => shown.toast.id === id)?.toast;
    const key = toastKey(id);
    if (!toast?.action || running.has(key)) return;
    running.add(key);
    updateTimer(id);
    let isDone = false;
    let error: GlintError | null = null;
    try {
      const result = await invokeCommand('toast_action', { toastId: id, action: toast.action.id });
      isDone = result.kind !== 'cancelled';
    } catch (e) {
      error = report(e);
    } finally {
      running.delete(key);
    }
    if (error) {
      const canRetry = isShown(id) && error.code !== 'not-found';
      showToast(canRetry ? toast : { ...toast, action: null }, error);
    } else if (isDone) removeToast(id);
    else if (isShown(id)) restartTimer(toast);
  }

  const subscriptions = [
    useEvent('quick-card', 'quick-card:show', showCard),
    useEvent('quick-card', 'quick-card:hide', ({ shotId }) => cardHidden(shotId)),
    useEvent('quick-card', 'toast:show', (toast) => showToast(toast, null)),
    useEvent('quick-card', 'toast:hide', ({ id }) => removeToast(id)),
  ];
  Promise.all(subscriptions)
    .then(() => invokeCommand('quick_card_ready', {}))
    .catch(report);

  const observer = new ResizeObserver(() => {
    if (!isEmpty()) layout.resize();
  });
  onMounted(() => {
    if (content.value) observer.observe(content.value);
  });
  onScopeDispose(() => {
    observer.disconnect();
    layout.dispose();
    for (const timer of timers.values()) timer.pause();
  });

  return {
    card,
    cardError,
    toasts,
    act,
    dragCard,
    hoverCard,
    moveOnCard,
    hoverToast,
    dismissToast,
    runToastAction,
  };
}
