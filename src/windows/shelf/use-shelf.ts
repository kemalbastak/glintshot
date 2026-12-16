import {
  computed,
  nextTick,
  onMounted,
  onScopeDispose,
  shallowRef,
  watch,
  type ShallowRef,
} from 'vue';
import { useI18n } from 'vue-i18n';
import { invokeCommand } from '../../ipc/commands';
import { shownError } from '../../ipc/errors';
import type {
  CommandErrorView,
  ErrorCode,
  ShelfFrameView,
  ShelfItem,
  ShelfPage,
  ShelfPosition,
  ShelfSection,
  ShelfSettingsTab,
  ShelfView,
} from '../../ipc/types';
import { useEvent } from '../../ipc/use-event';
import { twoAnimationFramesWithin } from '../animation-frames';
import type { Orientation, ShelfAction } from './keys';
import { ListQuery, type Ask, type Scope } from './list-query';
import {
  buttonOf,
  emptyList,
  keyOf,
  nameOf,
  tabsOf,
  userOf,
  type ListState,
  type Saving,
} from './list-state';
import { motionEnd, type Motion } from './motion';
import { ResizeCalls } from './resize-calls';
import { isPicture, pictureNote } from './preview-facts';
import { useFileStatus } from './use-file-status';
import { usePreview } from './use-preview';
import { useSections } from './use-sections';

type Phase = 'blank' | 'loading' | 'failed' | 'ready';

const FRAMES_WITHIN_MS = 50;
const LOADING_AFTER_MS = 150;
const NUMBERS_AFTER_MS = 300;
const ERROR_MS = 6_000;
const MINUTE_MS = 60_000;
const COUNT_AFTER_MS = 300;
const USER_OUTCOMES: ReadonlySet<ErrorCode> = new Set([
  'not-found',
  'clipboard-failed',
  'clipboard-busy',
  'history-failed',
  'limit-reached',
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

export function useShelf(panel: Readonly<ShallowRef<Element | null>>) {
  const { t } = useI18n();

  const isOpen = shallowRef(false);
  const opening = shallowRef(0);
  const frame = shallowRef<ShelfFrameView | null>(null);
  const isPaused = shallowRef(false);
  const motion = shallowRef<Motion>('away');
  const leaving = shallowRef<object | null>(null);
  const docking = shallowRef<object | null>(null);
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
  const queue = shallowRef<readonly number[]>([]);
  const hasQueueShortcut = shallowRef(false);
  const isNumbered = shallowRef(false);
  const now = shallowRef(Date.now());
  const error = shallowRef<string | null>(null);
  const announcement = shallowRef<{ id: number; text: string } | null>(null);
  const isAssigning = shallowRef(false);
  const files = useFileStatus(failure);
  const { sections, ...sectionChanges } = useSections({
    failed: showError,
    created: (id, item) => {
      if (item === null) showSection({ user: id });
      else assignTo(item, id);
    },
    deleted: leaveSection,
  });

  const orientation = computed<Orientation>(() => {
    const position = frame.value?.position ?? 'bottom';
    return position === 'left' || position === 'right' ? 'vertical' : 'horizontal';
  });
  const isMoving = computed(() => docking.value !== null);
  const selected = computed(() => items.value.find(({ id }) => id === selectedId.value) ?? null);
  const queuePlaces = computed(
    (): ReadonlyMap<number, number> => new Map(queue.value.map((id, at) => [id, at + 1])),
  );
  const listState = computed<ListState | null>(() => {
    if (phase.value !== 'ready') return { kind: phase.value };
    if (items.value.length > 0) return null;
    return emptyList(answered.value.section, answered.value.text, saving.value);
  });

  const preview = usePreview(selectedId, {
    framed: (next) => setFrame(next),
    failure,
    notFramed: () => showError(t('shelf.error.preview')),
    notRead: (id, refusal) => refused(id, refusal, t('shelf.error.preview')),
  });
  const place = computed(() => items.value.findIndex(({ id }) => id === selectedId.value) + 1);
  const previewStatus = computed(() => {
    if (!preview.isOpen.value) return [];
    const position = t('shelf.preview.position', { n: place.value, total: total.value });
    const picture = preview.picture.value === 'failed' ? [t('shelf.preview.pictureFailed')] : [];
    const note = pictureNote(preview.content.value);
    return [position, ...picture, ...(note ? [t(note)] : [])];
  });

  let told: number | null = null;
  let applied: number | null = null;
  let closed = -1;
  let reported = -1;
  let actual: ShelfFrameView | null = null;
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
  let countTimer = 0;
  let countAfterMs = 0;
  let said = 0;
  let queueTurn = 0;

  function announce(text: string): void {
    said += 1;
    announcement.value = { id: said, text };
  }

  function setQueue(ids: readonly number[]): void {
    queueTurn += 1;
    queue.value = ids;
  }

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
      motion.value = 'in';
    }, LOADING_AFTER_MS);
  }

  function stopTimers(): void {
    window.clearInterval(minuteTimer);
    window.clearTimeout(loadingTimer);
    window.clearTimeout(countTimer);
    dropNumbers();
    hideError();
  }

  function select(id: number | null): void {
    if (id === selectedId.value) return;
    selectedId.value = id;
    mask();
  }

  watch(
    selectedId,
    () => {
      isAssigning.value = false;
    },
    { flush: 'sync' },
  );

  function setItems(list: readonly ShelfItem[]): void {
    const chosen = survivor(items.value, list, selectedId.value);
    items.value = list;
    select(chosen);
  }

  function stopWork(): void {
    stopTimers();
    mask();
    announcement.value = null;
    applied = null;
    moved = null;
    isOutdatedOnArrival = false;
    listQuery.restart(null);
    resizes.stop();
    acting = null;
    docking.value = null;
  }

  function reset(): void {
    stopWork();
    preview.drop();
    sectionChanges.stopNaming();
    isAssigning.value = false;
    leaving.value = null;
    files.clear();
    items.value = [];
    setQueue([]);
    total.value = 0;
    selectedId.value = null;
    section.value = 'all';
    query.value = '';
    answered.value = { section: 'all', text: '' };
  }

  function begin(): void {
    reset();
    opening.value += 1;
    motion.value = 'away';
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
    await twoAnimationFramesWithin(FRAMES_WITHIN_MS);
    if (generation !== (applied ?? told) || leaving.value !== null) return;
    motion.value = 'in';
    await nextTick();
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

  function setFrame(next: ShelfFrameView): void {
    if (next.position !== actual?.position) preview.close();
    actual = next;
    if (!resizes.isBusy) frame.value = next;
  }

  function apply(view: ShelfView | null): void {
    if (view === null) {
      if (leaving.value === null) end();
      return;
    }
    const { generation, position, size, min, max, savingAny, savingImages, page } = view;
    if (generation <= closed || generation === applied) return;
    if (!isOpen.value || (told !== null && told !== generation)) begin();
    told = generation;
    applied = generation;
    setFrame(moved ?? { position, size, min, max });
    isPaused.value = !view.saving;
    saving.value = { savingAny, savingImages };
    sections.value = view.sections;
    setQueue(view.queue);
    hasQueueShortcut.value = view.hasQueueShortcut;
    listQuery.restart(page?.next ?? null);
    if (page) takeSearch(page, { section: 'all', text: '' });
    else setPhase('failed');
    void reportPaint(generation);
    if (isOutdatedOnArrival)
      request(query.value === '' && section.value === 'all' ? 'refresh' : 'search');
  }

  function loadFailed(e: unknown): void {
    failure(e);
    if (applied !== null || leaving.value !== null || (told === null && closed >= 0)) return;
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

  function countSoon(counted: ShelfSection, n: number): void {
    window.clearTimeout(countTimer);
    const count = (): void =>
      announce(t('shelf.announce.count', { section: nameOf(counted, sections.value, t), n }, n));
    if (countAfterMs === 0) count();
    else countTimer = window.setTimeout(count, countAfterMs);
  }

  function take(page: ShelfPage, asked: Ask, scope: Scope): void {
    if (asked === 'search') {
      takeSearch(page, scope);
      countSoon(scope.section, page.total);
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
    ask: async (scope, after, limit) => {
      const turn = queueTurn;
      const query = { ...scope, after, limit };
      const { queue: ids, ...page } = await invokeCommand('shelf_items', { query });
      if (turn === queueTurn) setQueue(ids);
      return page;
    },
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
    window.clearTimeout(countTimer);
    countAfterMs = COUNT_AFTER_MS;
    request('search');
  }

  function showSection(next: ShelfSection): void {
    if (keyOf(next) === keyOf(section.value)) return;
    section.value = next;
    countAfterMs = 0;
    request('search');
  }

  function turnSection(by: 1 | -1): void {
    const tabs = tabsOf(sections.value);
    const open = keyOf(section.value);
    const at = tabs.findIndex((tab) => keyOf(tab) === open) + by;
    showSection(tabs.at(at % tabs.length) ?? 'all');
  }

  function leaveSection(id: number): void {
    items.value = items.value.map((one) => (one.section === id ? { ...one, section: null } : one));
    if (userOf(section.value) === id) showSection('all');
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
    else if (button === 'openSettings') openSettings('clipboard');
  }

  function openSettings(tab: ShelfSettingsTab): void {
    invokeCommand('shelf_open_settings', { tab }).catch(failure);
  }

  function close(): void {
    invokeCommand('shelf_close', {}).catch(failure);
  }

  function escape(): void {
    if (query.value !== '') search('');
    else close();
  }

  const resizes = new ResizeCalls({
    send: (size, commit) => invokeCommand('shelf_resize', { size, commit }),
    done: (next) => {
      const shown = next ?? actual;
      if (shown) setFrame(shown);
    },
    failed: failure,
  });

  function resize(size: number): void {
    if (frame.value) frame.value = { ...frame.value, size };
    resizes.resize(size);
  }

  async function setPosition(position: ShelfPosition): Promise<void> {
    if (isMoving.value || position === frame.value?.position) return;
    const turn = {};
    const isCurrent = (): boolean => docking.value === turn;
    docking.value = turn;
    motion.value = 'out';
    await motionEnd(panel.value);
    if (!isCurrent()) return;
    let refusal: CommandErrorView | null = null;
    try {
      const next = await invokeCommand('shelf_set_position', { position });
      if (isCurrent()) setFrame(next);
    } catch (e) {
      refusal = failure(e);
    }
    if (!isCurrent()) return;
    motion.value = 'away';
    await nextTick();
    await twoAnimationFramesWithin(FRAMES_WITHIN_MS);
    if (!isCurrent()) return;
    motion.value = 'in';
    docking.value = null;
    if (refusal) showError(t('shelf.error.position'));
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

  function removeGone(id: number): void {
    setQueue(queue.value.filter((queued) => queued !== id));
    remove(id);
  }

  function refused(id: number, { code }: CommandErrorView, text: string): void {
    if (code === 'not-found') removeGone(id);
    showError(code === 'not-found' ? t('error.not-found') : text);
  }

  async function attempt<T>(
    command: () => Promise<T>,
    done: (answer: T) => void,
    refuse: (refusal: CommandErrorView) => void,
  ): Promise<void> {
    if (acting !== null) return;
    const turn = {};
    acting = turn;
    hideError();
    try {
      const answer = await command();
      if (acting === turn) done(answer);
    } catch (e) {
      const refusal = failure(e);
      if (acting === turn) refuse(refusal);
    } finally {
      if (acting === turn) acting = null;
    }
  }

  function act(
    { id }: ShelfItem,
    failed: string,
    command: () => Promise<unknown>,
    done: () => void = () => undefined,
  ): Promise<void> {
    return attempt(command, done, (refusal) => refused(id, refusal, failed));
  }

  function pasteItem(item: ShelfItem, plain: boolean): void {
    if (plain && !item.plain) {
      announce(t('shelf.noPlainText'));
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
      announce(t(pinned ? 'shelf.announce.pinned' : 'shelf.announce.unpinned'));
      if (!pinned && answered.value.section === 'pinned') remove(id);
      else items.value = items.value.map((one) => (one.id === id ? { ...one, pinned } : one));
    });
  }

  function assignTo(id: number, next: number | null): void {
    const item = items.value.find((one) => one.id === id);
    if (!item || item.section === next) return;
    const command = () => invokeCommand('shelf_set_section', { id, section: next });
    void act(item, t('shelf.error.section'), command, () => {
      const name = next === null ? '' : nameOf({ user: next }, sections.value, t);
      announce(
        next === null ? t('shelf.announce.noSection') : t('shelf.announce.section', { name }),
      );
      const open = userOf(answered.value.section);
      if (open !== null && open !== next) remove(id);
      else {
        items.value = items.value.map((one) => (one.id === id ? { ...one, section: next } : one));
      }
    });
  }

  function assign(next: number | null): void {
    isAssigning.value = false;
    if (selectedId.value !== null) assignTo(selectedId.value, next);
  }

  function removeSelected(): void {
    const item = selected.value;
    if (!item) return;
    const { id } = item;
    const command = () => invokeCommand('shelf_delete', { id });
    void act(item, t('shelf.error.delete'), command, () => {
      announce(t('shelf.announce.deleted'));
      removeGone(id);
    });
  }

  function toggleQueued(): void {
    const item = selected.value;
    if (!item) return;
    const { id } = item;
    void attempt(
      () => invokeCommand('shelf_queue_toggle', { id }),
      (ids) => {
        setQueue(ids);
        const n = queuePlaces.value.get(id);
        announce(n === undefined ? t('shelf.queue.removed') : t('shelf.queue.place', { n }));
      },
      (refusal) => refused(id, refusal, t(refusal.messageKey)),
    );
  }

  function clearQueue(): void {
    void attempt(
      () => invokeCommand('shelf_queue_clear', {}),
      (ids) => {
        setQueue(ids);
        announce(t('shelf.queue.removed'));
      },
      ({ messageKey }) => showError(t(messageKey)),
    );
  }

  function pasteNextQueued(): void {
    void attempt(
      () => invokeCommand('shelf_queue_paste', {}),
      (pasted) => {
        if (pasted === null) setQueue([]);
      },
      () => showError(t('shelf.error.paste')),
    );
  }

  function edit(): void {
    const item = selected.value;
    if (!item || !isPicture(item)) return;
    const { id } = item;
    void act(item, t('shelf.preview.pictureFailed'), () => invokeCommand('shelf_edit', { id }));
  }

  function copyText(): void {
    const item = selected.value;
    const hasText = item?.plain || preview.content.value?.picture?.state === 'done';
    if (!item || !hasText) return;
    const { id } = item;
    const command = () => invokeCommand('shelf_copy_text', { id });
    void act(item, t('shelf.error.paste'), command, () => announce(t('toast.textCopied')));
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
      announce(text);
    } catch (e) {
      const refusal = failure(e);
      if (hold === turn) refused(item.id, refusal, t('shelf.error.reveal'));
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

  function togglePreview(): void {
    if (isMoving.value) return;
    const wasOpen = preview.isOpen.value;
    preview.toggle();
    if (wasOpen) announce(t('shelf.preview.closed'));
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
      case 'preview':
        return togglePreview();
      case 'edit':
        return edit();
      case 'copyText':
        return copyText();
      case 'assign':
        isAssigning.value = selected.value !== null;
        return;
      case 'queue':
        return toggleQueued();
      case 'number':
        return holdNumbers();
      case 'escape':
        return escape();
      case 'close':
        return close();
      default:
    }
  }

  async function hide(generation: number, isAnimated: boolean): Promise<void> {
    closed = Math.max(closed, generation);
    if (told !== null && told > generation) return;
    if (isAnimated && isOpen.value) {
      const turn = {};
      stopWork();
      leaving.value = turn;
      motion.value = 'out';
      await motionEnd(panel.value);
      if (leaving.value !== turn) return;
    }
    end();
    if (reported >= generation) return;
    reported = generation;
    await nextTick();
    invokeCommand('shelf_hidden', { generation }).catch(failure);
  }

  const listening = [
    preview.listening,
    useEvent('shelf', 'shelf:show', ({ generation }) => {
      if (generation !== applied) {
        begin();
        told = generation;
      }
      void load();
    }),
    useEvent('shelf', 'shelf:hide', ({ generation, animate }) => void hide(generation, animate)),
    useEvent('shelf', 'shelf:moved', (next) => {
      if (applied === null) moved = next;
      setFrame(next);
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
    isLeaving: computed(() => leaving.value !== null),
    isMoving,
    isPaused,
    opening,
    motion,
    frame,
    orientation,
    section,
    sections,
    ...sectionChanges,
    isAssigning,
    assign,
    stopAssigning: () => {
      isAssigning.value = false;
    },
    query,
    items,
    total,
    revision,
    selectedId,
    selected,
    listState,
    revealed,
    statuses: files.statuses,
    queue,
    queuePlaces,
    hasQueueShortcut,
    clearQueue,
    pasteNextQueued,
    isNumbered,
    now,
    error,
    announcement,
    place,
    isPreviewOpen: preview.isOpen,
    previewContent: preview.content,
    previewPicture: preview.picture,
    previewStatus,
    settlePicture: preview.settlePicture,
    openSettings,
    select,
    search,
    showSection,
    setPosition,
    resize,
    commitSize: (size: number) => resizes.commit(size),
    pasteId,
    pressStateButton,
    showFiles: files.show,
    loadMore: () => request('more'),
    run,
    release,
    dropNumbers,
  };
}
