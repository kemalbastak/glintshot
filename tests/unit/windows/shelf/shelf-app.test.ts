import { flushPromises } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PasteResult, ShelfFrameView, ShelfView } from '../../../../src/ipc/types';
import { accessibleName, missingAccessibleNames } from '../../../setup/a11y';
import {
  held,
  imageItem,
  picturePreview,
  refusal,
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

const frames = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 60));
const focused = (): string => accessibleName(document.activeElement ?? document.body);
const selectedTab = (): string =>
  accessibleName(document.querySelector('[role="tab"][aria-selected="true"]') ?? document.body);
const isShown = (): boolean => document.querySelector('[role="dialog"]') !== null;
const direction = (): string | null | undefined =>
  document.querySelector('[role="listbox"]')?.getAttribute('aria-orientation');
const panelClass = (): string => document.querySelector('.shelf__panel')?.className ?? '';
const throws = (code: Parameters<typeof refusal>[0]) => () => {
  throw refusal(code);
};

const frame = (over: Partial<ShelfFrameView> = {}): ShelfFrameView => ({
  position: 'bottom',
  size: 300,
  min: 220,
  max: 640,
  ...over,
});

function playMotions() {
  const motion = held<void>();
  vi.spyOn(Element.prototype, 'getAnimations').mockReturnValue([
    { finished: motion.promise } as unknown as Animation,
  ]);
  return motion;
}

describe('sections and actions with the mouse', () => {
  it('shows a pressed section and keeps the text and the focus', async () => {
    await shelf.open();
    await shelf.type('note');
    await shelf.click('Links');
    expect(shelf.queries().at(-1)).toMatchObject({ section: 'links', text: 'note' });
    expect(selectedTab()).toBe('Links');
    await shelf.click('Links');
    expect(shelf.queries()).toHaveLength(2);
    const press = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
    shelf.control('Code').element.dispatchEvent(press);
    expect(press.defaultPrevented).toBe(true);
  });

  it('gives the same calls for the buttons and the keys', async () => {
    await shelf.open();
    await shelf.click('Pin');
    await shelf.press('p', { metaKey: true });
    expect(shelf.callsTo('shelf_pin')).toEqual([
      { id: 1, pinned: true },
      { id: 1, pinned: false },
    ]);
    await shelf.click('Delete');
    expect(shelf.callsTo('shelf_delete')).toEqual([{ id: 1 }]);
    await shelf.click('Paste as plain text');
    expect(shelf.callsTo('shelf_paste')).toEqual([{ id: 2, plain: true }]);
    await shelf.type('a');
    await shelf.click('Close');
    expect(shelf.callsTo('shelf_close')).toHaveLength(1);
  });

  it('ignores a second press while the first one runs', async () => {
    await shelf.open();
    const paste = held<PasteResult>();
    shelf.responses.shelf_paste = () => paste.promise;
    await shelf.click('Paste');
    await shelf.click('Paste');
    await shelf.click('Delete');
    expect(shelf.callsTo('shelf_paste')).toHaveLength(1);
    expect(shelf.callsTo('shelf_delete')).toEqual([]);
  });

  it('shows the paused chip only while saving is off', async () => {
    await shelf.open({ saving: false, savingAny: true });
    expect(document.body.textContent).toContain('Saving is off');
    await shelf.hide(1);
    shelf.responses.shelf_ready = () => shelfView({ generation: 2 });
    await shelf.show(2);
    expect(document.body.textContent).not.toContain('Saving is off');
  });

  it('leaves no control without a name', async () => {
    await shelf.open();
    await shelf.type('a');
    await shelf.click('Change panel position');
    expect(missingAccessibleNames(document.body)).toEqual([]);
  });
});

describe('a low shelf', () => {
  it.each([
    [259.9, 0],
    [260, 5],
  ])('at %i px has %i buttons below the cards and still shows an error', async (size, count) => {
    await shelf.open({ size });
    const buttons = ['Paste', 'Paste as plain text', 'Pin', 'Delete', 'Close'];
    const shown = [...document.querySelectorAll('button')].map(accessibleName);
    expect(buttons.filter((name) => shown.includes(name))).toHaveLength(count);
    shelf.responses.shelf_paste = throws('clipboard-failed');
    await shelf.press('Enter');
    expect(shelf.alert()).toBe("Couldn't copy this item. Try again.");
  });

  it('gives the focus back to the search when an error takes the buttons away', async () => {
    await shelf.open();
    (shelf.control('Delete').element as HTMLElement).focus();
    shelf.responses.shelf_delete = throws('history-failed');
    await shelf.click('Delete');
    expect(shelf.alert()).toBe("Couldn't delete this item. Try again.");
    expect(document.activeElement).toBe(shelf.search().element);
  });
});

describe('announcing', () => {
  it('says what happened to an item, also twice in a row', async () => {
    await shelf.open();
    await shelf.press('p', { metaKey: true });
    expect(shelf.announced()).toBe('Pinned');
    await shelf.press('p', { metaKey: true });
    expect(shelf.announced()).toBe('Unpinned');
    await shelf.press('Backspace', { metaKey: true });
    const said = document.querySelector('[role="status"]')?.firstElementChild;
    expect(shelf.announced()).toBe('Deleted');
    await shelf.press('Backspace', { metaKey: true });
    expect(shelf.announced()).toBe('Deleted');
    expect(document.querySelector('[role="status"]')?.firstElementChild).not.toBe(said);
  });

  it('counts a section at once and a search 300 ms after its last letter', async () => {
    await shelf.open();
    shelf.responses.shelf_items = () => shelfPage(shelfItems(2), { total: 12 });
    await shelf.press('Tab');
    expect(shelf.announced()).toBe('Pinned: 12 items');
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    shelf.responses.shelf_items = () => shelfPage(shelfItems(1));
    await shelf.type('n');
    await vi.advanceTimersByTimeAsync(299);
    await shelf.type('no');
    await vi.advanceTimersByTimeAsync(299);
    expect(shelf.announced()).toBe('Pinned: 12 items');
    await vi.advanceTimersByTimeAsync(1);
    expect(shelf.announced()).toBe('Pinned: 1 item');
  });
});

describe('walking through the regions', () => {
  it('goes from the search to the dock, the grip and the buttons and back', async () => {
    await shelf.open();
    const walked: string[] = [];
    for (let turn = 0; turn < 5; turn += 1) {
      await shelf.press('F6');
      walked.push(focused());
    }
    for (let turn = 0; turn < 2; turn += 1) {
      await shelf.press('F6', { shiftKey: true });
      walked.push(focused());
    }
    const search = 'Search clipboard history';
    expect(walked).toEqual([
      'New section',
      'Change panel position',
      'Resize panel',
      'Paste',
      search,
      'Paste',
      'Resize panel',
    ]);
  });

  it('leaves Enter to a focused button and arrows to the focused grip', async () => {
    await shelf.open();
    await shelf.press('F6');
    expect((await shelf.press('Enter')).defaultPrevented).toBe(false);
    await shelf.press('F6');
    await shelf.press('F6');
    await shelf.press('ArrowRight');
    expect(shelf.selected()).toBe(1);
    expect(shelf.callsTo('shelf_paste')).toEqual([]);
  });
});

describe('changing the dock', () => {
  const move = async (name: string): Promise<void> => {
    await shelf.click('Change panel position');
    await shelf.click(name);
  };

  it('moves out, asks once, and comes back with the same section, text and item', async () => {
    await shelf.open();
    shelf.responses.shelf_items = () => shelfPage(shelfItems(3));
    await shelf.press('Tab');
    await shelf.type('a');
    await shelf.press('ArrowRight');
    await frames();
    const motion = playMotions();
    const moved = frame({ position: 'left', size: 380, min: 300, max: 700 });
    shelf.responses.shelf_set_position = () => moved;
    await move('Left');
    expect(panelClass()).toContain('shelf__panel--out');
    expect(shelf.callsTo('shelf_set_position')).toEqual([]);
    await shelf.click('Change panel position');
    expect(document.querySelector('[role="menu"]')).toBeNull();

    await motion.answer();
    expect(shelf.callsTo('shelf_set_position')).toEqual([{ position: 'left' }]);
    expect(direction()).toBe('vertical');
    await frames();
    expect(panelClass()).toContain('shelf__panel--in');
    expect(selectedTab()).toBe('Pinned');
    expect(shelf.search().element.value).toBe('a');
    expect(shelf.selected()).toBe(2);
    expect(document.activeElement).toBe(shelf.search().element);
  });

  it('comes back at the old edge with an error when it is refused', async () => {
    await shelf.open();
    shelf.responses.shelf_set_position = throws('internal');
    await move('Right');
    await frames();
    expect(direction()).toBe('horizontal');
    expect(panelClass()).toContain('shelf__panel--in');
    expect(shelf.alert()).toBe("Couldn't move the panel.");
  });

  it('asks nothing for the dock it is at or after it was closed', async () => {
    await shelf.open();
    await move('Bottom');
    const motion = playMotions();
    await move('Top');
    await shelf.hide(1, false);
    await motion.answer();
    expect(shelf.callsTo('shelf_set_position')).toEqual([]);
    expect(isShown()).toBe(false);
  });
});

describe('resizing', () => {
  let paint: FrameRequestCallback[];

  beforeEach(async () => {
    await shelf.open();
    await frames();
    paint = [];
    vi.stubGlobal('requestAnimationFrame', (run: FrameRequestCallback) => paint.push(run));
    vi.stubGlobal('cancelAnimationFrame', (id: number) => {
      paint[id - 1] = () => undefined;
    });
  });

  const nextFrame = async (): Promise<void> => {
    const due = paint.map((run) => run);
    paint.fill(() => undefined);
    for (const run of due) run(0);
    await flushPromises();
  };
  const pointer = (type: string, screenY = 0) =>
    shelf.control('Resize panel').trigger(type, { button: 0, isPrimary: true, screenY });

  it('sends the last size of a frame, one call at a time, and one final size', async () => {
    const answers = [held<ShelfFrameView>(), held<ShelfFrameView>(), held<ShelfFrameView>()];
    let asked = 0;
    shelf.responses.shelf_resize = () => answers[asked++]?.promise;
    await pointer('pointerdown', 500);
    for (const y of [490, 480, 470]) await pointer('pointermove', y);
    expect(shelf.callsTo('shelf_resize')).toEqual([]);
    await nextFrame();
    expect(shelf.callsTo('shelf_resize')).toEqual([{ size: 330, commit: false }]);

    for (const y of [460, 450]) await pointer('pointermove', y);
    await nextFrame();
    expect(shelf.callsTo('shelf_resize')).toHaveLength(1);
    await answers[0]?.answer(frame({ size: 330 }));
    await nextFrame();
    expect(shelf.callsTo('shelf_resize').slice(1)).toEqual([{ size: 350, commit: false }]);

    await pointer('pointermove', 440);
    await pointer('pointerup', 440);
    await pointer('lostpointercapture');
    expect(shelf.callsTo('shelf_resize')).toHaveLength(2);
    await answers[1]?.answer(frame({ size: 350 }));
    await answers[2]?.answer(frame({ size: 360 }));
    await nextFrame();
    expect(shelf.callsTo('shelf_resize').slice(2)).toEqual([{ size: 360, commit: true }]);
    expect(shelf.control('Resize panel').attributes('aria-valuenow')).toBe('360');
  });

  it('does not step back when an older size is told in between', async () => {
    const answer = held<ShelfFrameView>();
    shelf.responses.shelf_resize = () => answer.promise;
    const grip = shelf.control('Resize panel');
    await grip.trigger('keydown', { key: 'ArrowUp' });
    await nextFrame();
    await grip.trigger('keydown', { key: 'ArrowUp' });
    await grip.trigger('keyup', { key: 'ArrowUp' });
    shelf.events.emitTo('shelf', 'shelf:moved', frame({ size: 310 }));
    await flushPromises();
    await grip.trigger('keydown', { key: 'ArrowUp' });
    expect(grip.attributes('aria-valuenow')).toBe('330');
  });

  it('shows the real size again when a size is refused', async () => {
    shelf.responses.shelf_resize = throws('internal');
    const grip = shelf.control('Resize panel');
    await grip.trigger('keydown', { key: 'ArrowUp' });
    await grip.trigger('keyup', { key: 'ArrowUp' });
    await flushPromises();
    expect(grip.attributes('aria-valuenow')).toBe('300');
  });

  it('sends nothing more once the shelf is closed', async () => {
    await pointer('pointerdown', 500);
    await pointer('pointermove', 480);
    await shelf.hide(1, false);
    await nextFrame();
    expect(shelf.callsTo('shelf_resize')).toEqual([]);
  });
});

describe('motion', () => {
  it('waits out of sight until the items are painted', async () => {
    await shelf.open();
    expect(panelClass()).toContain('shelf__panel--away');
    expect(shelf.callsTo('shelf_painted')).toEqual([]);
    await frames();
    expect(panelClass()).toContain('shelf__panel--in');
    expect(shelf.callsTo('shelf_painted')).toHaveLength(1);
  });

  it('comes into sight with the placeholders when the items take long', async () => {
    await shelf.start();
    shelf.responses.shelf_ready = () => held<ShelfView>().promise;
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    await shelf.show(1);
    await vi.advanceTimersByTimeAsync(149);
    expect(panelClass()).toContain('shelf__panel--away');
    await vi.advanceTimersByTimeAsync(1);
    expect(panelClass()).toContain('shelf__panel--in');
  });

  it('reports the hide once after the motion and takes no key meanwhile', async () => {
    await shelf.open();
    await frames();
    const motion = playMotions();
    await shelf.hide(1);
    expect(panelClass()).toContain('shelf__panel--out');
    expect(shelf.callsTo('shelf_hidden')).toEqual([]);
    await shelf.press('Enter');
    expect(shelf.callsTo('shelf_paste')).toEqual([]);
    await motion.answer();
    expect(isShown()).toBe(false);
    await shelf.hide(1, false);
    expect(shelf.callsTo('shelf_hidden')).toEqual([{ generation: 1 }]);
  });

  it('leaves at once without a motion, also in the middle of one', async () => {
    await shelf.open();
    await frames();
    const motion = playMotions();
    await shelf.hide(1);
    await shelf.hide(1, false);
    expect(isShown()).toBe(false);
    await motion.answer();
    expect(shelf.callsTo('shelf_hidden')).toEqual([{ generation: 1 }]);
  });

  it('still reports the hide when the answer says meanwhile that it is closed', async () => {
    await shelf.start();
    const ready = held<ShelfView | null>();
    shelf.responses.shelf_ready = () => ready.promise;
    await shelf.show(1);
    const motion = playMotions();
    await shelf.hide(1);
    await ready.answer(null);
    expect(panelClass()).toContain('shelf__panel--out');
    await motion.answer();
    expect(isShown()).toBe(false);
    expect(shelf.callsTo('shelf_hidden')).toEqual([{ generation: 1 }]);
  });

  it('opens again while it leaves and forgets the old hide', async () => {
    await shelf.open();
    await frames();
    const motion = playMotions();
    await shelf.hide(1);
    shelf.responses.shelf_ready = () => shelfView({ generation: 2 });
    await shelf.show(2);
    await motion.answer();
    await frames();
    expect(shelf.options()).toEqual([1, 2, 3]);
    expect(panelClass()).toContain('shelf__panel--in');
    expect(shelf.callsTo('shelf_hidden')).toEqual([]);
    expect(shelf.callsTo('shelf_painted').at(-1)).toEqual({ generation: 2 });
  });
});

describe('the keys and the focus of the preview', () => {
  const focus = (name: string): void => (shelf.control(name).element as HTMLElement).focus();

  it('types a Space into a search that has text', async () => {
    await shelf.open();
    shelf.responses.shelf_items = () => shelfPage(shelfItems(1));
    await shelf.type('two');
    expect((await shelf.press(' ')).defaultPrevented).toBe(false);
    expect(shelf.pane()).toBeNull();
    await shelf.type('');
    expect((await shelf.press(' ')).defaultPrevented).toBe(true);
    expect(shelf.pane()).not.toBeNull();
  });

  it('keeps the focus in the search, which takes no text meanwhile', async () => {
    await shelf.open();
    await shelf.press(' ');
    expect(document.activeElement).toBe(shelf.search().element);
    expect(shelf.search().element.readOnly).toBe(true);
    await shelf.press(' ');
    expect(shelf.search().element.readOnly).toBe(false);
  });

  it('opens the settings with Enter on the words that say reading is off, and pastes nothing', async () => {
    await shelf.open({ page: shelfPage([imageItem()]) });
    shelf.responses.shelf_preview = () => picturePreview('off');
    await shelf.press(' ');
    const link = shelf.pane()?.querySelector<HTMLElement>('[role="link"]');
    link?.focus();
    expect((await shelf.press('Enter')).defaultPrevented).toBe(false);
    link?.click();
    await flushPromises();
    expect(shelf.callsTo('shelf_open_settings')).toEqual([{ tab: 'clipboard' }]);
    expect(shelf.callsTo('shelf_paste')).toEqual([]);
  });

  it('gives the focus back to the search when the button under it goes away', async () => {
    await shelf.open({ page: shelfPage([imageItem(), ...shelfItems(1, 2)]) });
    await shelf.press(' ');
    focus('Open in editor');
    await shelf.press('ArrowRight');
    expect(document.activeElement).toBe(shelf.search().element);
    focus('Copy text');
    await shelf.press('Escape');
    expect(document.activeElement).toBe(shelf.search().element);
  });

  it('walks with F6 over what can be used beside the preview', async () => {
    await shelf.open();
    await shelf.press(' ');
    const walked: string[] = [];
    for (let turn = 0; turn < 5; turn += 1) {
      await shelf.press('F6');
      walked.push(focused());
    }
    const search = 'Search clipboard history';
    expect(walked).toEqual(['New section', 'Change panel position', 'Text', 'Paste', search]);
  });
});
