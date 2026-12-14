import { computed, nextTick, onMounted, onScopeDispose, shallowRef } from 'vue';
import { useI18n } from 'vue-i18n';
import { invokeCommand } from '../../ipc/commands';
import { shownError } from '../../ipc/errors';
import type {
  CommandErrorView,
  ErrorCode,
  ShelfFrameView,
  ShelfItem,
  ShelfPage,
  ShelfSection,
  ShelfView,
} from '../../ipc/types';
import { useEvent } from '../../ipc/use-event';
import { twoAnimationFrames } from '../animation-frames';
import type { Orientation, ShelfAction } from './keys';
import { ListQuery, type Ask, type Scope } from './list-query';
import { buttonOf, emptyList, type ListState, type Saving } from './list-state';
import { useFileStatus } from './use-file-status';

type Phase = 'blank' | 'loading' | 'failed' | 'ready';

const SECTIONS: readonly ShelfSection[] = ['all', 'pinned', 'screenshots', 'links', 'code'];
const LOADING_AFTER_MS = 150;
const NUMBERS_AFTER_MS = 300;
const ERROR_MS = 6_000;
const MINUTE_MS = 60_000;
const USER_OUTCOMES: ReadonlySet<ErrorCode> = new Set([
  'not-found',
  'clipboard-failed',
  'clipboard-busy',
  'history-failed',
]);

const failure = (e: unknown): CommandErrorView => shownError('shelf', e, USER_OUTCOMES);

function survivor(
  before: readonly ShelfItem[],
  after: readonly ShelfItem[],
  selectedId: number | null,
): number | null {
  const left = new Set(after.map(({ id }) => id));
  const at = before.findIndex(({ id }) => id === selectedId);
  const inOrder = [...before.slice(Math.max(at, 0)), ...before.slice(0, Math.max(at, 0)).reverse()];
  return (inOrder.find(({ id }) => left.has(id)) ?? after[0])?.id ?? null;
}

export function useShelf() {
  const { t } = useI18n();

  const isOpen = shallowRef(false);
  const opening = shallowRef(0);
  const frame = shallowRef<ShelfFrameView | null>(null);
  const saving = shallowRef<Saving>({ savingAny: true, savingImages: true });
  const section = shallowRef<ShelfSection>('all');
  const query = shallowRef('');
  const answered = shallowRef<Scope>({ section: 'all', text: '' });
  const phase = shallowRef<Phase>('blank');
  const items = shallowRef<readonly ShelfItem[]>([]);
  const total = shallowRef(0);
  const revision = shallowRef(0);
  const selectedId = shallowRef<number | null>(null);
  const revealed = shallowRef<{ id: number; text: string } | null>(null);
  const isNumbered = shallowRef(false);
  const now = shallowRef(Date.now());
  const error = shallowRef<string | null>(null);
  const announcement = shallowRef<{ text: string } | null>(null);
  const files = useFileStatus(failure);

  const orientation = computed<Orientation>(() => {
    const position = frame.value?.position ?? 'bottom';
    return position === 'left' || position === 'right' ? 'vertical' : 'horizontal';
  });
  const selected = computed(() => items.value.find(({ id }) => id === selectedId.value) ?? null);
  const listState = computed<ListState | null>(() => {
    if (phase.value !== 'ready') return { kind: phase.value };
    if (items.value.length > 0) return null;
    return emptyList(answered.value.section, answered.value.text, saving.value);
  });

  let told: number | null = null;
  let applied: number | null = null;
  let closed = -1;
  let moved: ShelfFrameView | null = null;
  let isLoading = false;
  let loadAgain = false;
  let isOutdatedOnArrival = false;

  let acting: object | null = null;
  let hold: object | null = null;

  let loadingTimer = 0;
  let numbersTimer = 0;
  let errorTimer = 0;
  let minuteTimer = 0;

  function showError(text: string): void {
    window.clearTimeout(errorTimer);
    error.value = text;
    errorTimer = window.setTimeout(() => {
      error.value = null;
    }, ERROR_MS);
  }

  function hideError(): void {
    window.clearTimeout(errorTimer);
    error.value = null;
  }

  function mask(): void {
    hold = null;
    if (revealed.value === null) return;
    revealed.value = null;
    announcement.value = null;
  }

  function dropNumbers(): void {
    window.clearTimeout(numbersTimer);
    isNumbered.value = false;
  }

  function setPhase(next: Phase): void {
    window.clearTimeout(loadingTimer);
    phase.value = next;
    if (next !== 'blank') return;
    loadingTimer = window.setTimeout(() => {
      phase.value = 'loading';
    }, LOADING_AFTER_MS);
  }

  function stopTimers(): void {
    window.clearInterval(minuteTimer);
    window.clearTimeout(loadingTimer);
    dropNumbers();
    hideError();
  }

  function select(id: number | null): void {
    if (id === selectedId.value) return;
    selectedId.value = id;
    mask();
  }

  function setItems(list: readonly ShelfItem[]): void {
    const chosen = survivor(items.value, list, selectedId.value);
    items.value = list;
    select(chosen);
  }

  function reset(): void {
    stopTimers();
    mask();
    announcement.value = null;
    applied = null;
    moved = null;
    isOutdatedOnArrival = false;
    listQuery.restart(null);
    acting = null;
    files.clear();
    items.value = [];
    total.value = 0;
    selectedId.value = null;
    section.value = 'all';
    query.value = '';
    answered.value = { section: 'all', text: '' };
  }

  function begin(): void {
    reset();
    opening.value += 1;
    isOpen.value = true;
    setPhase('blank');
    minuteTimer = window.setInterval(() => {
      now.value = Date.now();
    }, MINUTE_MS);
  }

  function end(): void {
    reset();
    told = null;
    isOpen.value = false;
  }

  async function reportPaint(generation: number): Promise<void> {
    await nextTick();
    await twoAnimationFrames();
    if (generation !== (applied ?? told)) return;
    invokeCommand('shelf_painted', { generation }).catch(failure);
  }

  function takeSearch(page: ShelfPage, scope: Scope): void {
    answered.value = scope;
    now.value = Date.now();
    total.value = page.total;
    mask();
    items.value = page.items;
    selectedId.value = page.items[0]?.id ?? null;
    revision.value += 1;
    setPhase('ready');
  }

  function apply(view: ShelfView | null): void {
    if (view === null) {
      end();
      return;
    }
    const { generation, position, size, min, max, savingAny, savingImages, page } = view;
    if (generation <= closed || generation === applied) return;
    if (!isOpen.value || (told !== null && told !== generation)) begin();
    told = generation;
    applied = generation;
    frame.value = moved ?? { position, size, min, max };
    saving.value = { savingAny, savingImages };
    listQuery.restart(page?.next ?? null);
    if (page) takeSearch(page, { section: 'all', text: '' });
    else setPhase('failed');
    void reportPaint(generation);
    if (isOutdatedOnArrival)
      request(query.value === '' && section.value === 'all' ? 'refresh' : 'search');
  }

  function loadFailed(e: unknown): void {
    failure(e);
    if (applied !== null || (told === null && closed >= 0)) return;
    isOpen.value = true;
    setPhase('failed');
    if (told !== null) void reportPaint(told);
  }

  async function load(): Promise<void> {
    if (isLoading) {
      loadAgain = true;
      return;
    }
    isLoading = true;
    do {
      loadAgain = false;
      try {
        const view = await invokeCommand('shelf_ready', {});
        if (!loadAgain) apply(view);
      } catch (e) {
        if (!loadAgain) loadFailed(e);
      }
    } while (loadAgain);
    isLoading = false;
  }

  function take(page: ShelfPage, asked: Ask, scope: Scope): void {
    if (asked === 'search') {
      takeSearch(page, scope);
      return;
    }
    const before = asked === 'more' ? items.value : [];
    const known = new Set(before.map(({ id }) => id));
    now.value = Date.now();
    total.value = page.total;
    setItems([...before, ...page.items.filter(({ id }) => !known.has(id))]);
  }

  function queryFailed(e: unknown, asked: Ask | null): void {
    failure(e);
    if (asked === 'search') {
      items.value = [];
      select(null);
      setPhase('failed');
    } else if (asked !== null) {
      showError(t('shelf.error.load'));
    }
  }

  const listQuery = new ListQuery({
    ask: (scope, after, limit) =>
      invokeCommand('shelf_items', { query: { ...scope, after, limit } }),
    scope: () => ({ section: section.value, text: query.value }),
    loadedCount: () => items.value.length,
    take,
    failed: queryFailed,
  });

  function request(asked: Ask): void {
    if (applied === null) {
      isOutdatedOnArrival = true;
      return;
    }
    const isFirst = asked === 'refresh' && phase.value !== 'ready';
    listQuery.request(isFirst ? 'search' : asked);
  }

  function search(text: string): void {
    if (text === query.value) return;
    query.value = text;
    request('search');
  }

  function turnSection(by: 1 | -1): void {
    const at = SECTIONS.indexOf(section.value) + by + SECTIONS.length;
    section.value = SECTIONS[at % SECTIONS.length] ?? 'all';
    request('search');
  }

  function retry(): void {
    setPhase('blank');
    if (applied === null) void load();
    else request('search');
  }

  function pressStateButton(): void {
    const button = listState.value && buttonOf(listState.value);
    if (button === 'retry') retry();
    else if (button === 'clearSearch') search('');
    else if (button === 'openSettings') invokeCommand('shelf_open_settings', {}).catch(failure);
  }

  function escape(): void {
    if (query.value !== '') search('');
    else invokeCommand('shelf_close', {}).catch(failure);
  }

  function move(by: 1 | -1): void {
    const at = items.value.findIndex(({ id }) => id === selectedId.value);
    const target = items.value[at + by];
    if (target) select(target.id);
  }

  function remove(id: number): void {
    const left = items.value.filter((item) => item.id !== id);
    if (left.length === items.value.length) return;
    total.value -= 1;
    setItems(left);
    if (left.length === 0 && listQuery.hasMore) request('refresh');
  }

  function refused(id: number, { code }: CommandErrorView, text: string): void {
    if (code === 'not-found') remove(id);
    showError(code === 'not-found' ? t('error.not-found') : text);
  }

  async function act(
    { id }: ShelfItem,
    failed: string,
    command: () => Promise<unknown>,
    done?: () => void,
  ): Promise<void> {
    if (acting !== null) return;
    const turn = {};
    acting = turn;
    hideError();
    try {
      await command();
      if (acting === turn) done?.();
    } catch (e) {
      const refusal = failure(e);
      if (acting === turn) refused(id, refusal, failed);
    } finally {
      if (acting === turn) acting = null;
    }
  }

  function pasteItem(item: ShelfItem, plain: boolean): void {
    if (plain && !item.plain) {
      announcement.value = { text: t('shelf.noPlainText') };
      return;
    }
    const { id } = item;
    void act(item, t('shelf.error.paste'), () => invokeCommand('shelf_paste', { id, plain }));
  }

  function paste(plain: boolean): void {
    if (selected.value) pasteItem(selected.value, plain);
    else if (!plain) pressStateButton();
  }

  function pasteId(id: number): void {
    const item = items.value.find((one) => one.id === id);
    if (item) pasteItem(item, false);
  }

  function pin(): void {
    const item = selected.value;
    if (!item) return;
    const { id } = item;
    const pinned = !item.pinned;
    const command = () => invokeCommand('shelf_pin', { id, pinned });
    void act(item, t('shelf.error.pin'), command, () => {
      if (!pinned && answered.value.section === 'pinned') remove(id);
      else items.value = items.value.map((one) => (one.id === id ? { ...one, pinned } : one));
    });
  }

  function removeSelected(): void {
    const item = selected.value;
    if (!item) return;
    const { id } = item;
    const command = () => invokeCommand('shelf_delete', { id });
    void act(item, t('shelf.error.delete'), command, () => remove(id));
  }

  async function reveal(): Promise<void> {
    const item = selected.value;
    if (!item?.masked) return;
    const turn = {};
    hold = turn;
    try {
      const { text } = await invokeCommand('shelf_reveal', { id: item.id });
      if (hold !== turn) return;
      revealed.value = { id: item.id, text };
      announcement.value = { text };
    } catch (e) {
      const refusal = failure(e);
      if (hold === turn) refused(item.id, refusal, t(refusal.messageKey, refusal.params));
    }
  }

  function holdNumbers(): void {
    numbersTimer = window.setTimeout(() => {
      isNumbered.value = true;
    }, NUMBERS_AFTER_MS);
  }

  function release(): void {
    mask();
    dropNumbers();
  }

  function run(action: ShelfAction): void {
    switch (action.kind) {
      case 'move':
        return move(action.by);
      case 'section':
        return turnSection(action.by);
      case 'paste':
        return paste(action.plain);
      case 'pasteNth': {
        const item = items.value[action.index];
        return item && pasteItem(item, false);
      }
      case 'pin':
        return pin();
      case 'delete':
        return removeSelected();
      case 'reveal':
        return void reveal();
      case 'number':
        return holdNumbers();
      case 'escape':
        return escape();
      default:
    }
  }

  const listening = [
    useEvent('shelf', 'shelf:show', ({ generation }) => {
      if (generation !== applied) {
        begin();
        told = generation;
      }
      void load();
    }),
    useEvent('shelf', 'shelf:hide', async ({ generation }) => {
      closed = Math.max(closed, generation);
      if (told !== null && told > generation) return;
      end();
      await nextTick();
      invokeCommand('shelf_hidden', { generation }).catch(failure);
    }),
    useEvent('shelf', 'shelf:moved', (next) => {
      if (applied === null) moved = next;
      frame.value = next;
    }),
    useEvent('shelf', 'history:changed', () => request('refresh')),
  ];

  onMounted(async () => {
    await Promise.all(listening);
    await load();
  });
  onScopeDispose(end);

  return {
    isOpen,
    opening,
    frame,
    orientation,
    section,
    query,
    items,
    total,
    revision,
    selectedId,
    listState,
    revealed,
    statuses: files.statuses,
    isNumbered,
    now,
    error,
    announcement,
    select,
    search,
    pasteId,
    pressStateButton,
    showFiles: files.show,
    loadMore: () => request('more'),
    run,
    release,
    dropNumbers,
  };
}
