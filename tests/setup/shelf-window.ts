import { clearMocks, mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type DOMWrapper, type VueWrapper } from '@vue/test-utils';
import { vi } from 'vitest';
import { nextTick } from 'vue';
import { createAppI18n, type AppLocale } from '../../src/i18n';
import type {
  ErrorCode,
  PictureState,
  Platform,
  ShelfFrameView,
  ShelfItem,
  ShelfPage,
  ShelfPreview,
  ShelfQuery,
  ShelfView,
} from '../../src/ipc/types';
import { providePlatform } from '../../src/windows/platform';
import ShelfApp from '../../src/windows/shelf/ShelfApp.vue';
import { accessibleName } from './a11y';
import { routeTauriEvents } from './tauri-events';

export const NOW = 1_790_000_000_000;

export const shelfItem = (over: Partial<ShelfItem> = {}): ShelfItem => ({
  id: 1,
  kind: 'text',
  sensitive: null,
  masked: false,
  tail: null,
  preview: 'Meeting notes',
  title: null,
  app: 'Notes',
  usedAt: NOW - 180_000,
  pinned: false,
  truncated: false,
  reduced: false,
  width: null,
  height: null,
  chars: 13,
  bytes: 13,
  fileCount: null,
  plain: true,
  section: null,
  ...over,
});

export const maskedItem = (over: Partial<ShelfItem> = {}): ShelfItem =>
  shelfItem({
    sensitive: 'iban',
    masked: true,
    tail: '42',
    preview: null,
    chars: null,
    bytes: null,
    ...over,
  });

export const imageItem = (over: Partial<ShelfItem> = {}): ShelfItem =>
  shelfItem({
    kind: 'image',
    preview: null,
    chars: null,
    width: 1120,
    height: 680,
    plain: false,
    ...over,
  });

export const shelfItems = (count: number, from = 1): ShelfItem[] =>
  Array.from({ length: count }, (_, n) =>
    shelfItem({ id: from + n, preview: `Item ${from + n}`, usedAt: NOW - (from + n) * 1000 }),
  );

export const shelfPage = (items: ShelfItem[], over: Partial<ShelfPage> = {}): ShelfPage => ({
  items,
  total: items.length,
  next: null,
  ...over,
});

export const shelfView = (over: Partial<ShelfView> = {}): ShelfView => ({
  generation: 1,
  position: 'bottom',
  size: 300,
  min: 220,
  max: 640,
  saving: true,
  savingAny: true,
  savingImages: true,
  maskSensitive: true,
  page: shelfPage(shelfItems(3)),
  sections: [],
  queue: [],
  hasQueueShortcut: false,
  ...over,
});

export const shelfPreview = (over: Partial<ShelfPreview> = {}): ShelfPreview => ({
  item: shelfItem(),
  createdAt: NOW - 3_600_000,
  text: 'Meeting notes of the whole week',
  textCut: false,
  picture: null,
  ...over,
});

export const picturePreview = (state: PictureState, text: string | null = null): ShelfPreview =>
  shelfPreview({ item: imageItem(), text: null, picture: { state, text } });

const resizers = new Set<() => void>();

class WatchedResize implements ResizeObserver {
  constructor(private readonly changed: ResizeObserverCallback) {}

  private readonly report = (): void => this.changed([], this);

  observe(): void {
    resizers.add(this.report);
  }

  unobserve(): void {
    this.disconnect();
  }

  disconnect(): void {
    resizers.delete(this.report);
  }
}

export function stubListSize(width: number, height: number) {
  const size = { width, height };
  vi.stubGlobal('ResizeObserver', WatchedResize);
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockImplementation(() => size.width);
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockImplementation(() => size.height);
  return async (next: Partial<typeof size>): Promise<void> => {
    Object.assign(size, next);
    for (const report of resizers) report();
    await nextTick();
  };
}

type Answer = (args: Record<string, unknown>) => unknown;

export interface Held<T> {
  promise: Promise<T>;
  answer: (value: T) => Promise<void>;
  fail: (code: ErrorCode) => Promise<void>;
}

export const refusal = (code: ErrorCode) => ({ code, messageKey: `error.${code}`, params: {} });

export function held<T>(): Held<T> {
  const { promise, resolve, reject } = withResolvers<T>();
  return {
    promise,
    async answer(value) {
      resolve(value);
      await flushPromises();
    },
    async fail(code) {
      reject(refusal(code));
      await flushPromises();
    },
  };
}

function withResolvers<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((done, failed) => {
    resolve = done;
    reject = failed;
  });
  return { promise, resolve, reject };
}

export function shelfWindow() {
  const command = vi.fn<(name: string, args: Record<string, unknown>) => unknown>();
  const responses: Record<string, Answer> = {
    shelf_items: () => shelfPage([]),
    shelf_file_status: () => [],
    shelf_paste: () => ({ kind: 'pasted' }),
    shelf_preview: () => shelfPreview(),
    shelf_preview_frame: (): ShelfFrameView => {
      const { position, size, min, max } = shelfView();
      return { position, size, min, max };
    },
  };
  let queue: number[] = [];
  command.mockImplementation((name, args) => {
    const answer = responses[name]?.(args) ?? null;
    if (name !== 'shelf_items') return answer;
    return Promise.resolve(answer).then((page) => ({ queue, ...(page as ShelfPage) }));
  });
  const events = routeTauriEvents('shelf', command);
  mockConvertFileSrc('macos');
  stubListSize(1000, 200);
  let wrapper: VueWrapper | null = null;

  async function start({
    platform = 'macos',
    locale = 'en',
  }: { platform?: Platform; locale?: AppLocale } = {}): Promise<VueWrapper> {
    wrapper = mount(ShelfApp, {
      global: { plugins: [createAppI18n(locale), providePlatform(platform)] },
      attachTo: document.body,
    });
    await flushPromises();
    return wrapper;
  }

  async function show(generation: number): Promise<void> {
    events.emitTo('shelf', 'shelf:show', { generation });
    await flushPromises();
  }

  async function open(
    over: Partial<ShelfView> = {},
    options?: Parameters<typeof start>[0],
  ): Promise<VueWrapper> {
    const opened = await start(options);
    const view = shelfView(over);
    queue = view.queue;
    responses.shelf_ready = () => view;
    await show(view.generation);
    return opened;
  }

  const shown = (): VueWrapper => {
    if (!wrapper) throw new Error('the shelf window is not open');
    return wrapper;
  };

  const search = () => shown().get<HTMLInputElement>('[role="combobox"]');

  const controlNamed = (name: string): DOMWrapper<Element> => {
    const controls = shown().findAll('button, [role="separator"]');
    const control = controls.find(({ element }) => accessibleName(element) === name);
    if (!control) throw new Error(`no control is named ${name}`);
    return control;
  };

  const key = (type: 'keydown' | 'keyup', name: string, init: KeyboardEventInit = {}) => {
    const event = new KeyboardEvent(type, {
      key: name,
      bubbles: true,
      cancelable: true,
      ...init,
    });
    (document.activeElement ?? document.body).dispatchEvent(event);
    return event;
  };

  const callsTo = (name: string) =>
    command.mock.calls.filter(([called]) => called === name).map(([, args]) => args);

  return {
    events,
    responses,
    start,
    open,
    show,
    search,
    callsTo,
    previewed: () => callsTo('shelf_preview').map(({ id }) => id),
    frames: () => callsTo('shelf_preview_frame').map(({ open: isOpen }) => isOpen),
    pane: () => document.querySelector<HTMLElement>('[role="region"]'),
    fullPicture: () =>
      document.querySelector<HTMLImageElement>('[role="region"] img[src$="/image"]'),
    previewStatus: () => document.querySelectorAll('[role="status"]')[1]?.textContent ?? '',
    async textRead(id: number): Promise<void> {
      events.emitTo('shelf', 'history:text', { id });
      await flushPromises();
    },
    queries: () => callsTo('shelf_items').map(({ query }) => query as ShelfQuery),
    async hide(generation: number, animate = true): Promise<void> {
      events.emitTo('shelf', 'shelf:hide', { generation, animate });
      await flushPromises();
    },
    setQueue(ids: number[]): void {
      queue = ids;
    },
    async changed(): Promise<void> {
      const state = { total: 3, pinned: 0, kept: 0, oldCopy: false, readDenied: false };
      events.emitTo('shelf', 'history:changed', state);
      await flushPromises();
    },
    async press(name: string, init?: KeyboardEventInit): Promise<KeyboardEvent> {
      const event = key('keydown', name, init);
      await flushPromises();
      return event;
    },
    async release(name: string): Promise<void> {
      key('keyup', name);
      await flushPromises();
    },
    async type(text: string): Promise<void> {
      await search().setValue(text);
      await flushPromises();
    },
    options: () =>
      shown()
        .findAll('[role="option"]')
        .map((option) => Number(option.attributes('id')?.replace('shelf-item-', ''))),
    selected: (): number | null => {
      const id = search().attributes('aria-activedescendant');
      return id === undefined ? null : Number(id.replace('shelf-item-', ''));
    },
    queued: (): Record<string, string> =>
      Object.fromEntries(
        shown()
          .findAll('[role="option"]')
          .map((option) => [option.attributes('id'), option.find('[data-test="queued"]')] as const)
          .flatMap(([id = '', badge]) =>
            badge.exists() ? [[id.replace('shelf-item-', ''), badge.text()]] : [],
          ),
      ),
    alert: () => {
      const alert = shown().find('[role="alert"]');
      return alert.exists() ? alert.text() : null;
    },
    announced: () => shown().get('[role="status"]').text(),
    control: controlNamed,
    async click(name: string): Promise<void> {
      await controlNamed(name).trigger('click');
      await flushPromises();
    },
    close(): void {
      wrapper?.unmount();
      wrapper = null;
      clearMocks();
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
    },
  };
}
