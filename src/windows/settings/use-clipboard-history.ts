import { onMounted, shallowRef } from 'vue';
import { invokeCommand } from '../../ipc/commands';
import { shownError } from '../../ipc/errors';
import type {
  ClipboardOverview,
  CommandErrorView,
  ErrorCode,
  HistoryStateView,
} from '../../ipc/types';
import { useEvent } from '../../ipc/use-event';

const NO_USER_OUTCOMES: ReadonlySet<ErrorCode> = new Set();

const failure = (e: unknown): CommandErrorView => shownError('settings', e, NO_USER_OUTCOMES);

export function useClipboardHistory() {
  const history = shallowRef<HistoryStateView | null>(null);
  const ranges = shallowRef<Pick<ClipboardOverview, 'horizontal' | 'vertical'> | null>(null);
  const error = shallowRef<CommandErrorView | null>(null);
  let changes = 0;
  let loading = false;

  async function take(answer: Promise<ClipboardOverview>): Promise<void> {
    const before = changes;
    const { horizontal, vertical, ...state } = await answer;
    ranges.value = { horizontal, vertical };
    if (changes === before) history.value = state;
  }

  async function load(): Promise<void> {
    if (loading) return;
    loading = true;
    try {
      await take(invokeCommand('clipboard_overview', {}));
      error.value = null;
    } catch (e) {
      error.value = failure(e);
    } finally {
      loading = false;
    }
  }

  async function clear(keepPinned: boolean): Promise<CommandErrorView | null> {
    try {
      await take(invokeCommand('clipboard_clear', { keepPinned }));
      error.value = null;
      return null;
    } catch (e) {
      return failure(e);
    }
  }

  const subscribed = useEvent('settings', 'history:changed', (state) => {
    changes += 1;
    history.value = state;
    if (error.value) void load();
  });

  onMounted(async () => {
    await subscribed;
    await load();
  });

  return { history, ranges, error, clear };
}
