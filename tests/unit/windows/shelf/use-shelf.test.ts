import { flushPromises } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PasteResult, ShelfPage, ShelfRevealView, ShelfView } from '../../../../src/ipc/types';
import {
  held,
  imageItem,
  maskedItem,
  refusal,
  shelfItem,
  shelfItems,
  shelfPage,
  shelfView,
  shelfWindow,
} from '../../../setup/shelf-window';

let shelf: ReturnType<typeof shelfWindow>;

beforeEach(() => {
  shelf = shelfWindow();
});

afterEach(() => {
  shelf.close();
  vi.useRealTimers();
});

const text = (): string => document.body.textContent ?? '';
const frames = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 60));
const throws = (code: Parameters<typeof refusal>[0]) => () => {
  throw refusal(code);
};

function fakeTimers(): void {
  vi.useFakeTimers({
    toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'],
  });
}

async function elapse(ms: number): Promise<void> {
  await vi.advanceTimersByTimeAsync(ms);
  await flushPromises();
}

describe('opening the shelf', () => {
  it('asks once at the start and shows nothing while the shelf is closed', async () => {
    await shelf.start();
    expect(shelf.callsTo('shelf_ready')).toHaveLength(1);
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    await frames();
    expect(shelf.callsTo('shelf_painted')).toEqual([]);
  });

  it('shows the items of the answer and then reports the paint', async () => {
    await shelf.open({ generation: 7 });
    expect(shelf.callsTo('shelf_ready')).toHaveLength(2);
    expect(shelf.options()).toEqual([1, 2, 3]);
    expect(shelf.selected()).toBe(1);
    expect(document.activeElement).toBe(shelf.search().element);
    expect(shelf.callsTo('shelf_painted')).toEqual([]);
    await frames();
    expect(shelf.callsTo('shelf_painted')).toEqual([{ generation: 7 }]);
    expect(shelf.callsTo('shelf_items')).toEqual([]);
  });

  it('reports the paint after 50 ms when the page gets no animation frames', async () => {
    fakeTimers();
    vi.stubGlobal('requestAnimationFrame', () => 1);
    await shelf.open({ generation: 7 });
    await elapse(49);
    expect(shelf.callsTo('shelf_painted')).toEqual([]);
    await elapse(1);
    expect(shelf.callsTo('shelf_painted')).toEqual([{ generation: 7 }]);
  });

  it('calls once more for a show during a call and the newest answer wins', async () => {
    await shelf.start();
    const calls = [held<ShelfView>(), held<ShelfView>()];
    let asked = 0;
    shelf.responses.shelf_ready = () => calls[asked++]?.promise;
    await shelf.show(1);
    await shelf.show(2);
    await shelf.show(3);
    expect(asked).toBe(1);
    await calls[0]?.answer(shelfView({ generation: 1 }));
    expect(asked).toBe(2);
    expect(shelf.options()).toEqual([]);
    await calls[1]?.answer(shelfView({ generation: 3, page: shelfPage(shelfItems(1, 9)) }));
    expect(shelf.options()).toEqual([9]);
    await frames();
    expect(shelf.callsTo('shelf_painted')).toEqual([{ generation: 3 }]);
  });

  it('drops the answer of a shelf that was hidden before it', async () => {
    await shelf.start();
    const ready = held<ShelfView>();
    shelf.responses.shelf_ready = () => ready.promise;
    await shelf.show(4);
    await shelf.hide(4);
    await ready.answer(shelfView({ generation: 4 }));
    await frames();
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(shelf.callsTo('shelf_painted')).toEqual([]);
    expect(shelf.callsTo('shelf_hidden')).toEqual([{ generation: 4 }]);
  });

  it('keeps its state when the same generation is answered again', async () => {
    await shelf.open();
    await shelf.press('ArrowRight');
    await shelf.show(1);
    expect(shelf.selected()).toBe(2);
    await frames();
    expect(shelf.callsTo('shelf_painted')).toHaveLength(1);
  });

  it('drops everything on hide and starts clean for the next generation', async () => {
    const items = [imageItem(), shelfItem({ id: 2, preview: 'SENTINEL' })];
    await shelf.open({ page: shelfPage(items) });
    shelf.responses.shelf_items = () => shelfPage(items);
    await shelf.type('notes');
    await shelf.press('Tab');
    expect(document.querySelectorAll('img')).toHaveLength(1);
    await shelf.hide(1);
    expect(document.querySelector('img')).toBeNull();
    expect(document.body.innerHTML).not.toContain('SENTINEL');
    expect(shelf.callsTo('shelf_hidden')).toEqual([{ generation: 1 }]);

    const next = held<ShelfView>();
    shelf.responses.shelf_ready = () => next.promise;
    await shelf.show(2);
    expect(shelf.search().element.value).toBe('');
    expect(shelf.options()).toEqual([]);
    await next.answer(shelfView({ generation: 2 }));
    expect(shelf.options()).toEqual([1, 2, 3]);
    await shelf.type('a');
    expect(shelf.queries().at(-1)).toMatchObject({ section: 'all', text: 'a' });
  });

  it('ignores the hide of an older generation', async () => {
    await shelf.open({ generation: 2 });
    await shelf.hide(1);
    expect(shelf.options()).toEqual([1, 2, 3]);
    expect(shelf.callsTo('shelf_hidden')).toEqual([]);
  });

  it('asks again once when the history changed before the answer', async () => {
    await shelf.start();
    const ready = held<ShelfView>();
    shelf.responses.shelf_ready = () => ready.promise;
    shelf.responses.shelf_items = () => shelfPage(shelfItems(4));
    await shelf.show(1);
    await shelf.changed();
    await shelf.changed();
    expect(shelf.queries()).toEqual([]);
    await ready.answer(shelfView());
    expect(shelf.queries()).toHaveLength(1);
    expect(shelf.options()).toEqual([1, 2, 3, 4]);
  });

  it('keeps the frame that was told before the answer', async () => {
    await shelf.start();
    const ready = held<ShelfView>();
    shelf.responses.shelf_ready = () => ready.promise;
    await shelf.show(1);
    shelf.events.emitTo('shelf', 'shelf:moved', {
      position: 'left',
      size: 380,
      min: 300,
      max: 700,
    });
    await ready.answer(shelfView({ position: 'bottom' }));
    const direction = (): string | null | undefined =>
      document.querySelector('[role="listbox"]')?.getAttribute('aria-orientation');
    expect(direction()).toBe('vertical');
    shelf.events.emitTo('shelf', 'shelf:moved', { position: 'top', size: 300, min: 220, max: 600 });
    await flushPromises();
    expect(direction()).toBe('horizontal');
  });

  it('shows a failed call and calls again', async () => {
    await shelf.start();
    shelf.responses.shelf_ready = throws('internal');
    await shelf.show(5);
    expect(text()).toContain("Couldn't load your clipboard history");
    await frames();
    expect(shelf.callsTo('shelf_painted')).toEqual([{ generation: 5 }]);
    shelf.responses.shelf_ready = () => shelfView({ generation: 5 });
    await shelf.click('Try again');
    expect(shelf.options()).toEqual([1, 2, 3]);
    expect(shelf.queries()).toEqual([]);
  });

  it('asks for the items when the answer came without a page', async () => {
    await shelf.open({ page: null });
    expect(text()).toContain("Couldn't load your clipboard history");
    shelf.responses.shelf_items = () => shelfPage(shelfItems(2));
    await shelf.press('Enter');
    expect(shelf.options()).toEqual([1, 2]);
    expect(shelf.callsTo('shelf_ready')).toHaveLength(2);
    expect(shelf.callsTo('shelf_paste')).toEqual([]);
  });
});

describe('searching', () => {
  it('has one query in flight, one waiting, and shows the last text', async () => {
    await shelf.open();
    const pages = [held<ShelfPage>(), held<ShelfPage>()];
    let asked = 0;
    shelf.responses.shelf_items = () => pages[asked++]?.promise;
    for (const typed of ['n', 'no', 'not', 'note', 'notes']) await shelf.type(typed);
    expect(shelf.queries().map((query) => query.text)).toEqual(['n']);
    await pages[0]?.answer(shelfPage(shelfItems(1, 70)));
    expect(shelf.options()).toEqual([1, 2, 3]);
    await pages[1]?.answer(shelfPage(shelfItems(2, 80)));
    expect(shelf.queries().map((query) => query.text)).toEqual(['n', 'notes']);
    expect(shelf.options()).toEqual([80, 81]);
    expect(shelf.selected()).toBe(80);
  });

  it('ignores the failure of a query that a newer one replaced', async () => {
    await shelf.open();
    const pages = [held<ShelfPage>(), held<ShelfPage>()];
    let asked = 0;
    shelf.responses.shelf_items = () => pages[asked++]?.promise;
    await shelf.type('a');
    await shelf.type('ab');
    await pages[0]?.fail('history-failed');
    expect(shelf.options()).toEqual([1, 2, 3]);
    expect(text()).not.toContain("Couldn't load");
    await pages[1]?.answer(shelfPage(shelfItems(1, 5)));
    expect(shelf.options()).toEqual([5]);
  });

  it('drops an answer that comes after the shelf was hidden and opened again', async () => {
    await shelf.open();
    const late = held<ShelfPage>();
    shelf.responses.shelf_items = () => late.promise;
    await shelf.type('a');
    await shelf.hide(1);
    shelf.responses.shelf_ready = () => shelfView({ generation: 2 });
    await shelf.show(2);
    await late.answer(shelfPage(shelfItems(1, 70)));
    expect(shelf.options()).toEqual([1, 2, 3]);
    expect(shelf.queries()).toHaveLength(1);
  });

  it('turns the sections in a circle, keeps the text and selects the first result', async () => {
    await shelf.open();
    shelf.responses.shelf_items = () => shelfPage(shelfItems(3, 10));
    await shelf.type('a');
    await shelf.press('ArrowRight');
    for (let turn = 0; turn < 5; turn += 1) await shelf.press('Tab');
    await shelf.press('Tab', { shiftKey: true });
    expect(shelf.queries().map(({ section }) => section)).toEqual([
      'all',
      'pinned',
      'screenshots',
      'links',
      'code',
      'all',
      'code',
    ]);
    expect(shelf.queries().every((query) => query.text === 'a')).toBe(true);
    expect(shelf.selected()).toBe(10);
    expect(document.activeElement).toBe(shelf.search().element);
  });

  it('sends a typed character to the search from anywhere and lets it through', async () => {
    await shelf.open();
    shelf.search().element.blur();
    const event = await shelf.press('n');
    expect(document.activeElement).toBe(shelf.search().element);
    expect(event.defaultPrevented).toBe(false);
  });

  it('clears the text first and closes second', async () => {
    await shelf.open();
    await shelf.type('a');
    await shelf.press('Escape');
    expect(shelf.search().element.value).toBe('');
    expect(shelf.queries().at(-1)?.text).toBe('');
    expect(shelf.callsTo('shelf_close')).toEqual([]);
    await shelf.press('Escape');
    expect(shelf.callsTo('shelf_close')).toHaveLength(1);
  });
});

describe('paging', () => {
  const next = { usedAt: 5, id: 50 };
  const long = { page: shelfPage(shelfItems(50), { total: 60, next }) };
  const scrollTo = async (left: number): Promise<void> => {
    const list = document.querySelector('[role="listbox"]') as HTMLElement;
    list.scrollLeft = left;
    list.dispatchEvent(new Event('scroll'));
    await flushPromises();
  };

  it('adds the next page without doubling an item', async () => {
    await shelf.open(long);
    shelf.responses.shelf_items = () => shelfPage(shelfItems(11, 50), { total: 60 });
    await scrollTo(212 * 46);
    expect(shelf.queries()).toEqual([{ section: 'all', text: '', after: next, limit: 50 }]);
    await scrollTo(212 * 60);
    expect(shelf.options().slice(-2)).toEqual([59, 60]);
    expect(new Set(shelf.options()).size).toBe(shelf.options().length);
    expect(shelf.queries()).toHaveLength(1);
  });

  it('loads the whole range again after a change and keeps the selected item', async () => {
    await shelf.open(long);
    shelf.responses.shelf_items = () =>
      shelfPage(shelfItems(100, 51), { total: 400, next: { usedAt: 4, id: 150 } });
    await scrollTo(212 * 46);
    await shelf.press('ArrowRight');
    expect(shelf.selected()).toBe(2);
    const pages = [
      shelfPage([shelfItem({ id: 900 }), ...shelfItems(99)], {
        total: 401,
        next: { usedAt: 3, id: 99 },
      }),
      shelfPage(shelfItems(50, 100), { total: 401 }),
    ];
    shelf.responses.shelf_items = () => pages.shift();
    await shelf.changed();
    expect(shelf.queries().slice(1)).toEqual([
      { section: 'all', text: '', after: null, limit: 100 },
      { section: 'all', text: '', after: { usedAt: 3, id: 99 }, limit: 50 },
    ]);
    expect(shelf.selected()).toBe(2);
  });

  it.each<[string, number[], number | null]>([
    ['the next item', [1, 3], 3],
    ['the previous item at the end', [1], 1],
    ['nothing in an empty list', [], null],
  ])('selects %s when the selected one is gone', async (_name, left, selected) => {
    await shelf.open();
    await shelf.press('ArrowRight');
    shelf.responses.shelf_items = () =>
      shelfPage(shelfItems(3).filter(({ id }) => left.includes(id)));
    await shelf.changed();
    expect(shelf.selected()).toBe(selected);
  });
});

describe('acting on an item', () => {
  it('stops the selection at both ends', async () => {
    await shelf.open();
    await shelf.press('ArrowLeft');
    expect(shelf.selected()).toBe(1);
    for (let turn = 0; turn < 4; turn += 1) await shelf.press('ArrowRight');
    expect(shelf.selected()).toBe(3);
  });

  it('pastes once for a double press', async () => {
    await shelf.open();
    const paste = held<PasteResult>();
    shelf.responses.shelf_paste = () => paste.promise;
    await shelf.press('Enter');
    await shelf.press('Enter');
    expect(shelf.callsTo('shelf_paste')).toEqual([{ id: 1, plain: false }]);
    await paste.answer({ kind: 'copied', cause: 'targetGone' });
    expect(shelf.alert()).toBeNull();
    await shelf.press('Enter', { shiftKey: true });
    expect(shelf.callsTo('shelf_paste').at(-1)).toEqual({ id: 1, plain: true });
  });

  it('leaves the Enter that ends a composition in WebKit to the text', async () => {
    await shelf.open();
    const event = await shelf.press('Enter', { keyCode: 229 });
    expect(event.defaultPrevented).toBe(false);
    expect(shelf.callsTo('shelf_paste')).toEqual([]);
  });

  it('pastes the item with the number, counted from the first one', async () => {
    await shelf.open();
    await shelf.press('3', { metaKey: true });
    await shelf.press('4', { metaKey: true });
    expect(shelf.callsTo('shelf_paste')).toEqual([{ id: 3, plain: false }]);
  });

  it('says that an image has no plain text', async () => {
    await shelf.open({ page: shelfPage([imageItem()]) });
    await shelf.press('Enter', { shiftKey: true });
    expect(shelf.callsTo('shelf_paste')).toEqual([]);
    expect(shelf.announced()).toBe('This item has no plain text');
  });

  it.each([
    ['clipboard-failed', "Couldn't copy this item. Try again.", [1, 2, 3]],
    ['history-failed', "Couldn't copy this item. Try again.", [1, 2, 3]],
    ['not-found', 'This item is no longer available.', [2, 3]],
  ] as const)('answers a paste refused with %s', async (code, message, left) => {
    await shelf.open();
    shelf.responses.shelf_paste = throws(code);
    await shelf.press('Enter');
    expect(shelf.alert()).toBe(message);
    expect(shelf.options()).toEqual(left);
  });

  it('takes the error away after six seconds', async () => {
    await shelf.open();
    fakeTimers();
    shelf.responses.shelf_delete = throws('history-failed');
    await shelf.press('Backspace', { metaKey: true });
    await elapse(5_999);
    expect(shelf.alert()).toBe("Couldn't delete this item. Try again.");
    await elapse(1);
    expect(shelf.alert()).toBeNull();
  });

  it('pins and unpins with one key', async () => {
    await shelf.open();
    await shelf.press('p', { metaKey: true });
    await shelf.press('p', { metaKey: true });
    expect(shelf.callsTo('shelf_pin')).toEqual([
      { id: 1, pinned: true },
      { id: 1, pinned: false },
    ]);
    expect(shelf.options()).toEqual([1, 2, 3]);
  });

  it('takes an unpinned item out of the pinned section', async () => {
    await shelf.open();
    const pinned = shelfItems(3).map((item) => ({ ...item, pinned: true }));
    shelf.responses.shelf_items = () => shelfPage(pinned);
    await shelf.press('Tab');
    await shelf.press('p', { metaKey: true });
    expect(shelf.options()).toEqual([2, 3]);
    expect(shelf.selected()).toBe(2);
  });

  it('deletes the item also with text in the search and selects the next one', async () => {
    await shelf.open();
    shelf.responses.shelf_items = () => shelfPage(shelfItems(3));
    await shelf.type('a');
    await shelf.press('ArrowRight');
    const event = await shelf.press('Backspace', { metaKey: true });
    expect(event.defaultPrevented).toBe(true);
    expect(shelf.callsTo('shelf_delete')).toEqual([{ id: 2 }]);
    expect(shelf.options()).toEqual([1, 3]);
    expect(shelf.selected()).toBe(3);
    expect(shelf.search().element.value).toBe('a');
  });

  it('leaves a new opening alone when the answer of the last one fails', async () => {
    await shelf.open();
    const paste = held<PasteResult>();
    shelf.responses.shelf_paste = () => paste.promise;
    await shelf.press('Enter');
    await shelf.hide(1);
    shelf.responses.shelf_ready = () => shelfView({ generation: 2 });
    await shelf.show(2);
    await paste.fail('not-found');
    expect(shelf.alert()).toBeNull();
    expect(shelf.options()).toEqual([1, 2, 3]);
  });

  it('numbers the items while the modifier is held alone', async () => {
    await shelf.open();
    fakeTimers();
    await shelf.press('Meta', { metaKey: true });
    await elapse(299);
    expect(document.querySelectorAll('kbd')).toHaveLength(0);
    await elapse(1);
    expect(document.querySelectorAll('kbd')).toHaveLength(3);
    await shelf.release('Meta');
    expect(document.querySelectorAll('kbd')).toHaveLength(0);
    await shelf.press('Meta', { metaKey: true });
    await shelf.press('c', { metaKey: true });
    await elapse(400);
    expect(document.querySelectorAll('kbd')).toHaveLength(0);
  });
});

describe('the paste queue', () => {
  const add = { metaKey: true };
  const full = () => {
    throw { code: 'limit-reached', messageKey: 'shelf.queue.full', params: {} };
  };

  it('takes an item with one key, numbers its card, and lets it go with the same key', async () => {
    await shelf.open();
    const answers = [[1], []];
    shelf.responses.shelf_queue_toggle = () => answers.shift();
    await shelf.press('k', add);
    expect(shelf.queued()).toEqual({ 1: '1' });
    expect(shelf.announced()).toBe('Queued 1');
    await shelf.press('k', { ...add, repeat: true });
    expect(shelf.callsTo('shelf_queue_toggle')).toEqual([{ id: 1 }]);
    await shelf.press('k', add);
    expect(shelf.callsTo('shelf_queue_toggle')).toHaveLength(2);
    expect(shelf.queued()).toEqual({});
    expect(shelf.announced()).toBe('Removed from the queue');
  });

  it('takes a masked item with the button and lets it go with the same button', async () => {
    await shelf.open({ page: shelfPage([maskedItem()]) });
    const { id } = maskedItem();
    const answers = [[id], []];
    shelf.responses.shelf_queue_toggle = () => answers.shift();
    await shelf.click('Add to queue');
    expect(shelf.queued()).toEqual({ [id]: '1' });
    expect(shelf.announced()).toBe('Queued 1');
    await shelf.click('Remove from queue');
    expect(shelf.callsTo('shelf_queue_toggle')).toEqual([{ id }, { id }]);
    expect(shelf.queued()).toEqual({});
  });

  it('takes the item shown in the preview', async () => {
    await shelf.open();
    shelf.responses.shelf_queue_toggle = () => [2];
    await shelf.press(' ');
    await shelf.press('ArrowRight');
    await shelf.press('k', add);
    expect(shelf.callsTo('shelf_queue_toggle')).toEqual([{ id: 2 }]);
    expect(shelf.queued()).toEqual({ 2: '1' });
    expect(shelf.pane()?.textContent).toContain('Queued 1');
  });

  it('numbers the cards in the order of the queue, with items that are not in the list', async () => {
    await shelf.open({ queue: [2, 70, 1, 3] });
    expect(shelf.queued()).toEqual({ 1: '3', 2: '1', 3: '4' });
    await shelf.press('ArrowRight');
    shelf.responses.shelf_queue_toggle = () => [70, 1, 3];
    await shelf.press('k', add);
    expect(shelf.queued()).toEqual({ 1: '2', 3: '3' });
  });

  it('says once that it is full and changes nothing', async () => {
    const queue = Array.from({ length: 100 }, (_, n) => n + 2);
    await shelf.open({ queue });
    shelf.responses.shelf_queue_toggle = full;
    await shelf.press('k', add);
    const words = 'The paste queue is full (100 items). Paste or clear some first.';
    expect(shelf.alert()).toBe(words);
    expect(shelf.announced()).toBe('');
    expect(shelf.queued()).toEqual({ 2: '1', 3: '2' });
    expect(shelf.callsTo('report_frontend_error')).toEqual([]);
  });

  it('follows a deleted item but not one that only left the open section', async () => {
    const pinned = shelfItems(3).map((item) => ({ ...item, pinned: true }));
    await shelf.open({ queue: [1, 2, 3] });
    shelf.responses.shelf_items = () => shelfPage(pinned);
    await shelf.press('Tab');
    await shelf.press('p', { metaKey: true });
    expect(shelf.queued()).toEqual({ 2: '2', 3: '3' });
    await shelf.press('Backspace', { metaKey: true });
    expect(shelf.options()).toEqual([3]);
    expect(shelf.queued()).toEqual({ 3: '2' });
    expect(shelf.control('Paste queue, 2 items')).toBeDefined();
  });

  it('lets go of an item that turns out to be gone', async () => {
    await shelf.open({ queue: [1, 2] });
    shelf.responses.shelf_delete = throws('not-found');
    await shelf.press('Backspace', { metaKey: true });
    expect(shelf.options()).toEqual([2, 3]);
    expect(shelf.queued()).toEqual({ 2: '1' });
    expect(shelf.control('Paste queue, 1 item')).toBeDefined();
  });

  it('follows an item that the history let go while the shelf is open', async () => {
    await shelf.open({ queue: [70, 1, 2] });
    shelf.setQueue([1, 2]);
    shelf.responses.shelf_items = () => shelfPage(shelfItems(3));
    await shelf.changed();
    expect(shelf.queued()).toEqual({ 1: '1', 2: '2' });
    expect(shelf.control('Paste queue, 2 items')).toBeDefined();
  });

  it('keeps the newer queue when an older list answers late', async () => {
    await shelf.open({ queue: [2] });
    const late = held<ShelfPage>();
    shelf.responses.shelf_items = () => late.promise;
    await shelf.changed();
    shelf.responses.shelf_queue_toggle = () => [2, 1];
    await shelf.press('k', add);
    await late.answer(shelfPage(shelfItems(3)));
    expect(shelf.queued()).toEqual({ 1: '2', 2: '1' });
  });

  it('starts with the queue of the next opening', async () => {
    await shelf.open({ queue: [1, 2] });
    await shelf.hide(1);
    shelf.responses.shelf_ready = () => shelfView({ generation: 2, queue: [2] });
    await shelf.show(2);
    expect(shelf.queued()).toEqual({ 2: '1' });
  });
});

describe('revealing a masked item', () => {
  const masked = { page: shelfPage([maskedItem(), maskedItem({ id: 2 })]) };
  const secret = 'TR330006100519';

  it('shows the text while Option is down', async () => {
    await shelf.open(masked);
    shelf.responses.shelf_reveal = () => ({ text: secret });
    await shelf.press('Alt', { altKey: true });
    await shelf.press('Alt', { altKey: true, repeat: true });
    expect(shelf.callsTo('shelf_reveal')).toEqual([{ id: 1 }]);
    expect(document.querySelector('#shelf-item-1')?.textContent).toContain(secret);
    expect(shelf.announced()).toBe(secret);
    await shelf.release('Alt');
    expect(document.body.innerHTML).not.toContain(secret);
  });

  it.each([
    ['the window loses the focus', () => void window.dispatchEvent(new Event('blur'))],
    ['another item is selected', () => void shelf.press('ArrowRight')],
    ['the shelf hides', () => void shelf.hide(1)],
  ])('masks the text when %s', async (_name, act) => {
    await shelf.open(masked);
    shelf.responses.shelf_reveal = () => ({ text: secret });
    await shelf.press('Alt', { altKey: true });
    expect(text()).toContain(secret);
    act();
    await flushPromises();
    expect(document.body.innerHTML).not.toContain(secret);
  });

  it('ignores an answer after the key is up', async () => {
    await shelf.open(masked);
    const reveal = held<ShelfRevealView>();
    shelf.responses.shelf_reveal = () => reveal.promise;
    await shelf.press('Alt', { altKey: true });
    await shelf.release('Alt');
    await reveal.answer({ text: secret });
    expect(document.body.innerHTML).not.toContain(secret);
  });

  it('stays masked and says so when the text cannot be read', async () => {
    await shelf.open(masked);
    shelf.responses.shelf_reveal = throws('history-failed');
    await shelf.press('Alt', { altKey: true });
    expect(text()).toContain('•••• 42');
    expect(shelf.alert()).toBe("Couldn't show this item.");
  });

  it('asks nothing for an item that is not masked', async () => {
    await shelf.open();
    await shelf.press('Alt', { altKey: true });
    expect(shelf.callsTo('shelf_reveal')).toEqual([]);
  });
});

describe('file badges', () => {
  it('asks for the visible files once, one call at a time', async () => {
    const files = shelfItems(50).map((item) => ({ ...item, kind: 'file' as const }));
    const first = held<unknown>();
    const answers = [first.promise, []];
    await shelf.start();
    shelf.responses.shelf_file_status = () => answers.shift();
    shelf.responses.shelf_ready = () => shelfView({ page: shelfPage(files) });
    await shelf.show(1);
    const list = document.querySelector('[role="listbox"]') as HTMLElement;
    list.scrollLeft = 212 * 5;
    list.dispatchEvent(new Event('scroll'));
    await flushPromises();
    expect(shelf.callsTo('shelf_file_status')).toEqual([{ ids: [1, 2, 3, 4, 5, 6, 7, 8, 9] }]);
    await first.answer([{ id: 1, missing: true, bytes: null }]);
    expect(document.querySelector('#shelf-item-1')?.textContent).toContain('Missing');
    expect(shelf.callsTo('shelf_file_status')).toHaveLength(2);
    expect(shelf.callsTo('shelf_file_status')[1]).toEqual({ ids: [10, 11, 12, 13, 14] });
  });
});

describe('list states', () => {
  const none = shelfPage([]);

  it('stays blank for 150 ms and then shows that it loads', async () => {
    await shelf.start();
    const ready = held<ShelfView>();
    shelf.responses.shelf_ready = () => ready.promise;
    fakeTimers();
    await shelf.show(1);
    await elapse(149);
    expect(document.querySelector('[aria-busy="true"]')).toBeNull();
    await elapse(1);
    expect(document.querySelector('[aria-busy="true"]')).not.toBeNull();
    await ready.answer(shelfView());
    expect(document.querySelector('[aria-busy="true"]')).toBeNull();
  });

  it.each([
    ['all', {}, 'Nothing copied yet', 'Copy something and it shows up here.', null],
    ['all', { savingAny: false }, 'Clipboard history is off', "New copies aren't saved.", 'open'],
    ['pinned', {}, 'No pinned items', 'Select an item and press ⌘P to keep it here.', null],
    [
      'screenshots',
      {},
      'No screenshots yet',
      'Screenshots you take with Glintshot show up here.',
      null,
    ],
    [
      'screenshots',
      { savingImages: false },
      'No screenshots yet',
      "Images aren't being saved, so screenshots don't show up here.",
      'open',
    ],
    ['links', {}, 'No links yet', 'Web addresses you copy show up here.', null],
    ['code', { savingAny: false }, 'No code yet', 'Code you copy shows up here.', null],
  ] as const)(
    'explains an empty section %s with %o',
    async (section, over, title, help, action) => {
      await shelf.open({ page: none, ...over });
      const turns = ['all', 'pinned', 'screenshots', 'links', 'code'].indexOf(section);
      for (let turn = 0; turn < turns; turn += 1) await shelf.press('Tab');
      expect(text()).toContain(title);
      expect(text()).toContain(help);
      await shelf.press('Enter');
      expect(shelf.callsTo('shelf_open_settings')).toEqual(action ? [{ tab: 'clipboard' }] : []);
      expect(shelf.callsTo('shelf_paste')).toEqual([]);
    },
  );

  it('names the query and the section without results and clears the search', async () => {
    await shelf.open();
    await shelf.type('zebra');
    expect(text()).toContain('No results for “zebra”');
    expect(text()).toContain("Hidden sensitive items aren't searched.");
    await shelf.press('Tab');
    expect(text()).toContain('Only Pinned was searched. Press Tab for other sections.');
    await shelf.press('Enter');
    expect(shelf.search().element.value).toBe('');
  });

  it('offers a failed search again', async () => {
    await shelf.open();
    shelf.responses.shelf_items = throws('history-failed');
    await shelf.type('a');
    expect(shelf.options()).toEqual([]);
    expect(text()).toContain("Couldn't load your clipboard history");
    shelf.responses.shelf_items = () => shelfPage(shelfItems(2));
    await shelf.click('Try again');
    expect(shelf.options()).toEqual([1, 2]);
  });

  it('keeps the loaded items when loading them again fails', async () => {
    await shelf.open();
    shelf.responses.shelf_items = throws('history-failed');
    await shelf.changed();
    expect(shelf.options()).toEqual([1, 2, 3]);
    expect(shelf.alert()).toBe("Couldn't load your clipboard history");
  });
});
