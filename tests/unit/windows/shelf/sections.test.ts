import { flushPromises } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { ShelfSectionView, ShelfView } from '../../../../src/ipc/types';
import { accessibleName, missingAccessibleNames } from '../../../setup/a11y';
import {
  held,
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

afterEach(() => shelf.close());

const WORK = { id: 3, name: 'Work' };
const HOME = { id: 1, name: 'Home' };
const TRIPS = { id: 8, name: 'Trips' };
const BUILT_IN = ['All', 'Pinned', 'Screenshots', 'Links', 'Code'];
const SEARCH = 'Search clipboard history';
const FIELD = 'Section name';

const all = (selector: string): HTMLElement[] => [
  ...document.querySelectorAll<HTMLElement>(selector),
];
const names = (selector: string): string[] => all(selector).map(accessibleName);
const tabs = (): string[] => names('[role="tab"]');
const selectedTab = (): string[] => names('[role="tab"][aria-selected="true"]');
const focused = (): string => accessibleName(document.activeElement ?? document.body);
const menu = (): string[] => names('[role^="menuitem"]');
const field = (): HTMLInputElement | null =>
  document.querySelector<HTMLInputElement>(`input[aria-label="${FIELD}"]`);
const called = (...commands: string[]): unknown[] => commands.flatMap(shelf.callsTo);
const inSection = (item: number, section: number | null) => shelfItem({ id: item, section });

function write(name: string): void {
  const input = field();
  if (!input) throw new Error('there is no field for a name');
  input.value = name;
  input.dispatchEvent(new Event('input', { bubbles: true }));
}

async function openTabMenu(name: string): Promise<void> {
  const tab = all('[role="tab"]').find((one) => accessibleName(one) === name);
  tab?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
  await flushPromises();
}

const refuse = (messageKey: string) => () => {
  throw { code: 'invalid-input', messageKey, params: {} };
};
const answer = (sections: ShelfSectionView[]) => () => sections;

describe('a new section', () => {
  it('is named in a field at the button, then comes last, is open and is announced', async () => {
    await shelf.open({ sections: [WORK] });
    shelf.responses.shelf_section_create = answer([WORK, HOME]);
    await shelf.click('New section');
    expect(focused()).toBe(FIELD);
    expect(missingAccessibleNames(document.body)).toEqual([]);
    write('Home');
    await shelf.press('Enter');
    expect(shelf.callsTo('shelf_section_create')).toEqual([{ name: 'Home' }]);
    expect(tabs()).toEqual([...BUILT_IN, 'Work', 'Home']);
    expect(selectedTab()).toEqual(['Home']);
    expect(shelf.queries().at(-1)).toMatchObject({ section: { user: 1 } });
    expect(shelf.announced()).toBe('Home: 0 items');
    expect(document.body.textContent).toContain('No items in this section');
    expect(field()).toBeNull();
    expect(focused()).toBe(SEARCH);
  });

  it.each([
    ['shelf.section.invalid', 'Use 1 to 40 characters.'],
    ['shelf.section.taken', 'This name is already used.'],
    ['shelf.section.limit', 'You can have up to 20 sections.'],
  ])('that is refused with %s says why below the field and keeps the text', async (key, words) => {
    await shelf.open();
    shelf.responses.shelf_section_create = refuse(key);
    await shelf.click('New section');
    write('Wörk');
    await shelf.press('Enter');
    expect(shelf.alert()).toBe(words);
    const input = field();
    expect(input?.value).toBe('Wörk');
    expect(input?.getAttribute('aria-invalid')).toBe('true');
    const described = input?.getAttribute('aria-describedby') ?? '';
    expect(document.getElementById(described)?.textContent).toContain(words);
    expect(document.activeElement).toBe(input);
    expect(shelf.callsTo('report_frontend_error')).toEqual([]);
  });

  it('that cannot be stored says so at the field', async () => {
    await shelf.open();
    shelf.responses.shelf_section_create = () => {
      throw refusal('history-failed');
    };
    await shelf.click('New section');
    write('Work');
    await shelf.press('Enter');
    expect(shelf.alert()).toBe("Couldn't change the section. Try again.");
    expect(tabs()).toEqual(BUILT_IN);
  });

  it('that was cancelled while it was stored gets its tab but is not opened', async () => {
    await shelf.open();
    const stored = held<ShelfSectionView[]>();
    shelf.responses.shelf_section_create = () => stored.promise;
    await shelf.click('New section');
    write('Work');
    await shelf.press('Enter');
    await shelf.press('Enter');
    expect(shelf.callsTo('shelf_section_create')).toHaveLength(1);
    await shelf.press('Escape');
    await stored.answer([WORK]);
    expect(tabs()).toEqual([...BUILT_IN, 'Work']);
    expect(selectedTab()).toEqual(['All']);
  });
});

describe('the field for a name', () => {
  const typed = async (): Promise<HTMLInputElement> => {
    await shelf.open();
    await shelf.click('New section');
    write('Work');
    return field() as HTMLInputElement;
  };

  it('keeps its keys away from the shelf', async () => {
    await typed();
    shelf.responses.shelf_section_create = refuse('shelf.section.taken');
    for (const [key, init] of [
      ['Backspace', { metaKey: true }],
      [' ', {}],
      ['p', { metaKey: true }],
      ['1', { metaKey: true }],
      ['a', {}],
      ['ArrowRight', {}],
      ['Enter', {}],
    ] as const) {
      await shelf.press(key, init);
    }
    const commands = ['shelf_paste', 'shelf_delete', 'shelf_pin', 'shelf_preview_frame'];
    expect(called(...commands, 'shelf_items')).toEqual([]);
    expect(shelf.selected()).toBe(1);
    expect(field()?.value).toBe('Work');
  });

  it('takes Enter only when no character is being composed', async () => {
    await typed();
    await shelf.press('Enter', { isComposing: true });
    await shelf.press('Enter', { keyCode: 229 });
    expect(shelf.callsTo('shelf_section_create')).toEqual([]);
  });

  it.each<[string, (input: HTMLInputElement) => unknown]>([
    ['Escape', () => shelf.press('Escape')],
    ['Tab', () => shelf.press('Tab')],
    ['a lost focus', (input) => input.blur()],
    ['a press elsewhere', () => document.body.dispatchEvent(new Event('pointerdown'))],
  ])('is dropped by %s and gives the focus to its button', async (_name, leave) => {
    await leave(await typed());
    await flushPromises();
    expect(field()).toBeNull();
    expect(focused()).toBe('New section');
    expect(called('shelf_section_create', 'shelf_close', 'shelf_items')).toEqual([]);
  });

  it('is dropped when the search takes the focus, which then stays there', async () => {
    await typed();
    shelf.search().element.focus();
    await flushPromises();
    expect(field()).toBeNull();
    expect(focused()).toBe(SEARCH);
  });
});

describe('the menu of a section', () => {
  const three = { sections: [WORK, HOME, TRIPS] };

  it('has no move beyond the first and the last place', async () => {
    await shelf.open(three);
    const offered: string[][] = [];
    for (const { name } of three.sections) {
      await openTabMenu(name);
      expect(focused()).toBe('Rename');
      offered.push(menu());
      await shelf.press('Escape');
      expect(focused()).toBe(name);
    }
    expect(offered).toEqual([
      ['Rename', 'Move right', 'Delete section'],
      ['Rename', 'Move left', 'Move right', 'Delete section'],
      ['Rename', 'Move left', 'Delete section'],
    ]);
    await openTabMenu('Links');
    expect(menu()).toEqual([]);
  });

  it('opens from a button of the open section and keeps its keys away from the shelf', async () => {
    await shelf.open(three);
    expect(() => shelf.control('Section options')).toThrow();
    shelf.responses.shelf_items = () => shelfPage([inSection(1, 1)]);
    await shelf.click('Home');
    const asked = shelf.queries().length;
    await shelf.press('F6');
    expect(focused()).toBe('Section options');
    await shelf.click('Section options');
    for (const key of ['ArrowDown', 'ArrowDown', 'ArrowDown', 'ArrowDown', 'ArrowUp', 'Home']) {
      await shelf.press(key);
    }
    expect(focused()).toBe('Rename');
    await shelf.press('End');
    expect(focused()).toBe('Delete section');
    await shelf.press('Backspace', { metaKey: true });
    expect(shelf.callsTo('shelf_delete')).toEqual([]);
    await shelf.press('Tab');
    expect(menu()).toEqual([]);
    expect(focused()).toBe('Section options');
    expect(shelf.queries()).toHaveLength(asked);
  });

  it('renames in a field that has the old name', async () => {
    await shelf.open(three);
    shelf.responses.shelf_section_rename = answer([WORK, { id: 1, name: 'House' }, TRIPS]);
    await openTabMenu('Home');
    await shelf.click('Rename');
    expect(field()?.value).toBe('Home');
    expect(document.activeElement).toBe(field());
    write('House');
    await shelf.press('Enter');
    expect(shelf.callsTo('shelf_section_rename')).toEqual([{ id: 1, name: 'House' }]);
    expect(tabs()).toEqual([...BUILT_IN, 'Work', 'House', 'Trips']);
    expect(selectedTab()).toEqual(['All']);
  });

  it('moves by one place', async () => {
    await shelf.open(three);
    shelf.responses.shelf_section_move = answer([HOME, WORK, TRIPS]);
    await openTabMenu('Home');
    await shelf.click('Move left');
    expect(tabs()).toEqual([...BUILT_IN, 'Home', 'Work', 'Trips']);
    await openTabMenu('Work');
    await shelf.click('Move right');
    expect(shelf.callsTo('shelf_section_move')).toEqual([
      { id: 1, index: 0 },
      { id: 3, index: 2 },
    ]);
  });

  it('deletes only after a question and then shows everything', async () => {
    await shelf.open(three);
    shelf.responses.shelf_items = () => shelfPage([inSection(1, 1)]);
    await shelf.click('Home');
    shelf.responses.shelf_section_delete = answer([WORK, TRIPS]);
    await openTabMenu('Home');
    await shelf.click('Delete section');
    const question = document.querySelector('[role="alertdialog"]');
    expect(question?.textContent).toContain('Items stay in the history.');
    expect(focused()).toBe('Cancel');
    await shelf.press('Backspace', { metaKey: true });
    expect(shelf.callsTo('shelf_delete')).toEqual([]);
    await shelf.click('Cancel');
    expect(shelf.callsTo('shelf_section_delete')).toEqual([]);
    expect(focused()).toBe('Home');

    await openTabMenu('Home');
    await shelf.click('Delete section');
    const [confirm] = all('[role="alertdialog"] button').filter(
      (button) => accessibleName(button) === 'Delete',
    );
    confirm?.click();
    await flushPromises();
    expect(shelf.callsTo('shelf_section_delete')).toEqual([{ id: 1 }]);
    expect(tabs()).toEqual([...BUILT_IN, 'Work', 'Trips']);
    expect(selectedTab()).toEqual(['All']);
    expect(shelf.queries().at(-1)).toMatchObject({ section: 'all' });
    expect(focused()).toBe(SEARCH);
  });

  it('says in the row below when a change failed', async () => {
    await shelf.open(three);
    shelf.responses.shelf_section_move = () => {
      throw refusal('history-failed');
    };
    await openTabMenu('Home');
    await shelf.click('Move left');
    expect(shelf.alert()).toBe("Couldn't change the section. Try again.");
    expect(tabs()).toEqual([...BUILT_IN, 'Work', 'Home', 'Trips']);
  });
});

describe('putting an item into a section', () => {
  const save = () => shelf.press('s', { metaKey: true });
  const pick = async (name: string): Promise<void> => {
    all('[role^="menuitem"]')
      .find((item) => accessibleName(item) === name)
      ?.click();
    await flushPromises();
  };
  const checked = (): string[] => names('[role="menuitemradio"][aria-checked="true"]');
  const inRow = (): string[] =>
    all('.actions [aria-haspopup="menu"] .actions__label').map((label) => label.textContent ?? '');
  const two = (over: Partial<ShelfView> = {}): Partial<ShelfView> => ({
    sections: [WORK, HOME],
    page: shelfPage([inSection(1, null), inSection(2, 3)]),
    ...over,
  });

  it('offers every section and no section, and the name follows in the row of actions', async () => {
    await shelf.open(two());
    expect(inRow()).toEqual(['Add to section']);
    await save();
    expect(menu()).toEqual(['Work', 'Home', 'No section', 'New section…']);
    expect(checked()).toEqual(['No section']);
    expect(focused()).toBe('No section');
    await pick('Work');
    expect(menu()).toEqual([]);
    expect(focused()).toBe(SEARCH);
    expect(inRow()).toEqual(['Work']);
    expect(shelf.announced()).toBe('Moved to Work');

    await save();
    expect(checked()).toEqual(['Work']);
    await pick('Home');
    expect(inRow()).toEqual(['Home']);
    await save();
    await pick('Home');
    await save();
    await pick('No section');
    expect(inRow()).toEqual(['Add to section']);
    expect(shelf.announced()).toBe('Removed from its section');
    expect(shelf.callsTo('shelf_set_section')).toEqual([
      { id: 1, section: 3 },
      { id: 1, section: 1 },
      { id: 1, section: null },
    ]);
    expect(shelf.options()).toEqual([1, 2]);
  });

  it('takes an item that moved away out of the open section and selects the next', async () => {
    await shelf.open(two());
    const items = [inSection(1, 3), inSection(2, 3), inSection(3, 3)];
    shelf.responses.shelf_items = () => shelfPage(items);
    await shelf.click('Work');
    await save();
    await pick('Home');
    expect(shelf.options()).toEqual([2, 3]);
    expect(shelf.selected()).toBe(2);
  });

  it('puts the item into a new section and stays where it is', async () => {
    await shelf.open(two());
    shelf.responses.shelf_section_create = answer([WORK, HOME, TRIPS]);
    await save();
    await pick('New section…');
    expect(document.activeElement).toBe(field());
    write('Trips');
    await shelf.press('Enter');
    expect(shelf.callsTo('shelf_set_section')).toEqual([{ id: 1, section: 8 }]);
    expect(inRow()).toEqual(['Trips']);
    expect(selectedTab()).toEqual(['All']);
  });

  it('removes an item that is gone and keeps the name when the history fails', async () => {
    await shelf.open(two());
    shelf.responses.shelf_set_section = () => {
      throw refusal('not-found');
    };
    await save();
    await pick('Work');
    expect(shelf.options()).toEqual([2]);
    shelf.responses.shelf_set_section = () => {
      throw refusal('history-failed');
    };
    await save();
    await pick('Home');
    expect(shelf.alert()).toBe("Couldn't change the section. Try again.");
    await save();
    expect(checked()).toEqual(['Work']);
  });

  it('closes its menu with the item it was opened for', async () => {
    await shelf.open(two());
    await save();
    shelf.responses.shelf_items = () => shelfPage([inSection(2, 3)]);
    await shelf.changed();
    expect(menu()).toEqual([]);
    expect(focused()).toBe(SEARCH);
    shelf.responses.shelf_items = () => shelfPage([inSection(1, null), inSection(2, 3)]);
    await shelf.changed();
    await shelf.press('ArrowLeft');
    expect(shelf.selected()).toBe(1);
    expect(menu()).toEqual([]);
  });
});

describe('sections of the user among the others', () => {
  it('follow the built-in ones for Tab in both directions', async () => {
    await shelf.open({ sections: [WORK, HOME] });
    const walked: string[] = [];
    for (let turn = 0; turn < 7; turn += 1) {
      await shelf.press('Tab');
      walked.push(...selectedTab());
    }
    await shelf.press('Tab', { shiftKey: true });
    expect(walked).toEqual(['Pinned', 'Screenshots', 'Links', 'Code', 'Work', 'Home', 'All']);
    expect(selectedTab()).toEqual(['Home']);
    expect(shelf.queries().at(-1)).toMatchObject({ section: { user: 1 } });
  });

  it('are named when a search in them finds nothing', async () => {
    await shelf.open({ sections: [WORK] });
    await shelf.click('Work');
    await shelf.type('note');
    expect(document.body.textContent).toContain('Only Work was searched.');
  });

  it('come with the next opening and stay on the screen until then', async () => {
    await shelf.open({ sections: [WORK] });
    await shelf.hide(1);
    const next = held<ShelfView>();
    shelf.responses.shelf_ready = () => next.promise;
    await shelf.show(2);
    expect(tabs()).toEqual([...BUILT_IN, 'Work']);
    const page = shelfPage(shelfItems(2));
    await next.answer(shelfView({ generation: 2, sections: [HOME, WORK], page }));
    expect(tabs()).toEqual([...BUILT_IN, 'Home', 'Work']);
    expect(called('shelf_items')).toEqual([]);
  });
});
