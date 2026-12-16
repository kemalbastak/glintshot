import { flushPromises } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { PasteResult, ShelfView } from '../../../../src/ipc/types';
import { accessibleName } from '../../../setup/a11y';
import { held, refusal, shelfWindow } from '../../../setup/shelf-window';

let shelf: ReturnType<typeof shelfWindow>;

beforeEach(() => {
  shelf = shelfWindow();
});

afterEach(() => shelf.close());

const CHIP = 'Paste queue, 3 items';
const SEARCH = 'Search clipboard history';

const names = (selector: string): string[] =>
  [...document.querySelectorAll(selector)].map(accessibleName);
const chips = (): string[] => names('button').filter((name) => name.startsWith('Paste queue'));
const menu = (): string[] => names('[role="menuitem"]');
const focused = (): string => accessibleName(document.activeElement ?? document.body);
const open = (over: Partial<ShelfView> = {}) => shelf.open({ queue: [2, 1, 3], ...over });

describe('the chip of the queue', () => {
  it.each([
    [[], []],
    [[7], ['Paste queue, 1 item']],
    [[2, 1, 3], [CHIP]],
  ])('for %j is named %j', async (queue, named) => {
    await open({ queue });
    expect(chips()).toEqual(named);
  });

  it('opens its menu with the keys, and Escape goes back to it and leaves the shelf open', async () => {
    await open();
    const chip = shelf.control(CHIP);
    expect(chip.attributes()).toMatchObject({ 'aria-haspopup': 'menu', 'aria-expanded': 'false' });
    (chip.element as HTMLElement).focus();
    expect((await shelf.press('Enter')).defaultPrevented).toBe(false);
    await shelf.click(CHIP);
    expect(chip.attributes('aria-expanded')).toBe('true');
    expect(menu()).toEqual(['Paste next', 'Clear queue', 'Assign a shortcut']);
    expect(focused()).toBe('Paste next');
    await shelf.press('ArrowDown');
    expect(focused()).toBe('Clear queue');
    await shelf.press('Escape');
    expect(menu()).toEqual([]);
    expect(focused()).toBe(CHIP);
    expect(shelf.callsTo('shelf_close')).toEqual([]);
    expect(shelf.callsTo('shelf_paste')).toEqual([]);
  });

  it('closes its menu when it is pressed again', async () => {
    await open();
    await shelf.click(CHIP);
    await shelf.click(CHIP);
    expect(menu()).toEqual([]);
    expect(focused()).toBe(CHIP);
  });

  it('offers a shortcut only while there is none and opens that tab of the settings', async () => {
    await open();
    await shelf.click(CHIP);
    await shelf.click('Assign a shortcut');
    expect(shelf.callsTo('shelf_open_settings')).toEqual([{ tab: 'shortcuts' }]);
    shelf.close();
    shelf = shelfWindow();
    await open({ hasQueueShortcut: true });
    await shelf.click(CHIP);
    expect(menu()).toEqual(['Paste next', 'Clear queue']);
  });

  it('empties the queue, says so and goes back to the search', async () => {
    await open();
    shelf.responses.shelf_queue_clear = () => [];
    await shelf.click(CHIP);
    await shelf.click('Clear queue');
    expect(shelf.callsTo('shelf_queue_clear')).toHaveLength(1);
    expect(chips()).toEqual([]);
    expect(shelf.queued()).toEqual({});
    expect(shelf.announced()).toBe('Removed from the queue');
    expect(focused()).toBe(SEARCH);
  });

  it('gives the focus to the search when it goes away under it', async () => {
    await open({ queue: [1] });
    (shelf.control('Paste queue, 1 item').element as HTMLElement).focus();
    shelf.responses.shelf_queue_toggle = () => [];
    await shelf.press('k', { metaKey: true });
    expect(chips()).toEqual([]);
    expect(focused()).toBe(SEARCH);
  });
});

describe('Paste next', () => {
  const pasteNext = async (): Promise<void> => {
    await shelf.click(CHIP);
    await shelf.click('Paste next');
  };

  it('sends one command and leaves with the hide that follows', async () => {
    await open();
    const pasted = held<PasteResult>();
    shelf.responses.shelf_queue_paste = () => pasted.promise;
    await pasteNext();
    await pasteNext();
    expect(shelf.callsTo('shelf_queue_paste')).toHaveLength(1);
    await shelf.hide(1);
    await pasted.answer({ kind: 'pasted' });
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(shelf.callsTo('shelf_hidden')).toEqual([{ generation: 1 }]);
  });

  it.each(['clipboard-failed', 'clipboard-busy', 'history-failed'] as const)(
    'says below the list that it was refused with %s and keeps the queue',
    async (code) => {
      await open();
      shelf.responses.shelf_queue_paste = () => {
        throw refusal(code);
      };
      await pasteNext();
      expect(shelf.alert()).toBe("Couldn't copy this item. Try again.");
      expect(chips()).toEqual([CHIP]);
      expect(shelf.options()).toEqual([1, 2, 3]);
      expect(shelf.callsTo('report_frontend_error')).toEqual([]);
    },
  );

  it('drops the chip when nothing that was queued is left', async () => {
    await open();
    shelf.responses.shelf_queue_paste = () => null;
    await pasteNext();
    await flushPromises();
    expect(chips()).toEqual([]);
    expect(shelf.alert()).toBeNull();
  });
});
