import { flushPromises, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type {
  AppRefView,
  ClipboardOverview,
  HistoryStateView,
  SettingsPatchView,
  SettingsView,
  ShelfPosition,
} from '../../../src/ipc/types';
import { missingAccessibleNames } from '../../setup/a11y';
import { clipboardOverview as overview, settingsView } from '../../setup/settings';
import { settingsWindow } from '../../setup/settings-window';

type Clipboard = SettingsView['settings']['clipboard'];

const FULL = 500;
const HISTORY_ERROR = "Couldn't load your clipboard history.";
const OLD_COPY =
  "History that can't be opened here will be deleted, including its images. You can't undo this.";
const ADD = 'Add app…';
const CLEAR = 'Clear all history…';
const OTHER = 'Choose another app…';

const notes = { id: 'com.example.notes', name: 'Notes' };
const bank = { id: 'com.example.bank', name: 'Bank' };
const mail = { id: 'com.example.mail', name: 'Mail' };

const empty: HistoryStateView = {
  total: 0,
  pinned: 0,
  kept: 0,
  oldCopy: false,
  readDenied: false,
};
const view = (clipboard: Partial<Clipboard> = {}): SettingsView => settingsView({ clipboard });
const failure = (code: string, messageKey = `error.${code}`) => ({ code, messageKey, params: {} });

let page: ReturnType<typeof settingsWindow>;
let wrapper: VueWrapper;

beforeEach(() => {
  page = settingsWindow();
  page.responses.clipboard_overview = () => overview();
});

afterEach(() => {
  page.close();
  vi.useRealTimers();
});

async function open(clipboard: Partial<Clipboard> = {}): Promise<void> {
  wrapper = await page.open('#clipboard', view(clipboard));
}

function toggle(label: string) {
  const found = wrapper.findAll('label').find((l) => l.text() === label);
  if (!found) throw new Error(`no toggle labelled ${label}`);
  return found.get<HTMLInputElement>('input');
}

const slider = () => wrapper.get<HTMLInputElement>('input[type="range"]');
const keep = () => wrapper.get<HTMLSelectElement>('select[aria-label="Keep history"]');
const keepLabels = () =>
  keep()
    .findAll('option')
    .map((option) => option.text());
const dialog = () => wrapper.find('dialog');
const disabled = (name: string) => (page.button(name).element as HTMLButtonElement).disabled;
const focusedName = () =>
  document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.textContent?.trim();
const status = () =>
  wrapper
    .findAll('[role="status"]')
    .map((node) => node.text())
    .filter((text) => text !== '');

async function click(name: string): Promise<void> {
  page.button(name).element.focus();
  await page.button(name).trigger('click');
  await flushPromises();
}

async function changed(state: Partial<HistoryStateView>): Promise<void> {
  page.events.emitTo('settings', 'history:changed', { ...empty, ...state });
  await flushPromises();
}

function held<T>() {
  let settle: (value: T) => void = () => undefined;
  let refuse: (error: unknown) => void = () => undefined;
  const promise = new Promise<T>((resolve, reject) => {
    settle = resolve;
    refuse = reject;
  });
  return { promise, settle, refuse };
}

describe('clipboard tab', () => {
  it('shows the stored values and writes nothing on open', async () => {
    await open();
    expect(wrapper.findAll('h2').map((heading) => heading.text())).toEqual([
      'Appearance',
      'History',
      'Privacy',
    ]);
    expect(page.button('Bottom').attributes('aria-pressed')).toBe('true');
    expect(slider().element.value).toBe('300');
    expect(keep().element.value).toBe('30');
    expect(keepLabels()).toEqual(['1 day', '7 days', '30 days', '90 days', 'Forever']);
    expect(toggle('Play a sound when something is copied').element.checked).toBe(false);
    expect(toggle('Make text in images searchable').element.checked).toBe(true);
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
    expect(page.alerts()).toEqual([]);
    expect(page.patches()).toEqual([]);
  });

  it('opens from the navigation and when the app asks for it', async () => {
    wrapper = await page.open('', view());
    await click('Clipboard');
    expect(wrapper.get('h2').text()).toBe('Appearance');
    await click('General');
    page.events.emitTo('settings', 'settings:show-tab', { tab: 'clipboard' });
    await flushPromises();
    expect(wrapper.get('h2').text()).toBe('Appearance');
  });

  it.each<[string, Partial<Clipboard>, () => Promise<unknown>, SettingsPatchView]>([
    ['position', {}, () => click('Left'), { op: 'setShelfPosition', value: 'left' }],
    ['height', {}, () => slider().setValue('420'), { op: 'setShelfHeight', value: 420 }],
    [
      'width',
      { shelf: { position: 'right', horizontalHeight: 300, verticalWidth: 380 } },
      () => slider().setValue('500'),
      { op: 'setShelfWidth', value: 500 },
    ],
    [
      'save',
      {},
      () => toggle('Save clipboard history').setValue(false),
      { op: 'setClipboardEnabled', value: false },
    ],
    ['longer', {}, () => keep().setValue('90'), { op: 'setRetentionDays', value: 90 }],
    ['forever', {}, () => keep().setValue('forever'), { op: 'setRetentionDays', value: null }],
    [
      'text',
      {},
      () => toggle('Text').setValue(false),
      { op: 'setClipboardType', value: { kind: 'text', on: false } },
    ],
    [
      'images',
      {},
      () => toggle('Images').setValue(false),
      { op: 'setClipboardType', value: { kind: 'image', on: false } },
    ],
    [
      'links',
      {},
      () => toggle('Links').setValue(false),
      { op: 'setClipboardType', value: { kind: 'link', on: false } },
    ],
    [
      'files',
      {},
      () => toggle('Files').setValue(false),
      { op: 'setClipboardType', value: { kind: 'file', on: false } },
    ],
    [
      'colors',
      {},
      () => toggle('Colors').setValue(false),
      { op: 'setClipboardType', value: { kind: 'color', on: false } },
    ],
    [
      'text in images',
      {},
      () => toggle('Make text in images searchable').setValue(false),
      { op: 'setOcrImages', value: false },
    ],
    [
      'copy sound',
      {},
      () => toggle('Play a sound when something is copied').setValue(true),
      { op: 'setCopySound', value: true },
    ],
    [
      'mask',
      {},
      () => toggle('Hide card numbers, IBANs and access keys').setValue(false),
      { op: 'setMaskSensitive', value: false },
    ],
    [
      'password managers',
      {},
      () => toggle("Don't save items copied from password managers").setValue(false),
      { op: 'setSkipPasswordManagers', value: false },
    ],
    [
      'remove an excluded app',
      { excludedApps: [notes] },
      () => click('Remove Notes'),
      { op: 'removeExcludedApp', value: { id: notes.id } },
    ],
  ])('each control writes its key: %s', async (_name, clipboard, act, patch) => {
    await open(clipboard);
    await act();
    await flushPromises();
    expect(dialog().exists()).toBe(false);
    expect(page.patches()).toEqual([patch]);
  });

  it('puts a control back and shows the error if a change is refused', async () => {
    await open();
    page.reject({ code: 'internal' });
    await toggle('Images').setValue(false);
    await flushPromises();
    expect(toggle('Images').element.checked).toBe(true);
    expect(page.alerts()).toEqual(['Something went wrong.']);
  });

  it('says what the save switch and an empty choice of types mean', async () => {
    const off = "New copies aren't saved. Existing history stays until you clear it.";
    const none = 'No type is selected, so nothing is saved.';
    await open();
    expect(wrapper.text()).not.toContain(off);
    expect(status()).toEqual([]);
    page.events.emitTo(
      'settings',
      'settings:changed',
      view({
        enabled: false,
        types: { text: false, image: false, link: false, file: false, color: false },
      }),
    );
    await flushPromises();
    expect(wrapper.text()).toContain(off);
    expect(status()).toEqual([none]);
    expect(wrapper.findAll('label input:disabled, select:disabled')).toHaveLength(0);
  });
});

describe('panel size', () => {
  const shelf = (position: ShelfPosition, size = 300) => ({
    shelf: { position, horizontalHeight: size, verticalWidth: 380 },
  });
  const shown = () => {
    const { min, max, value } = slider().element;
    return [min, max, value, slider().attributes('aria-valuetext'), wrapper.get('output').text()];
  };

  it('takes its range and value from the side the panel is on', async () => {
    await open(shelf('bottom'));
    expect(shown()).toEqual(['220', '640', '300', '300 px', '300 px']);
    expect(slider().attributes('step')).toBe('10');
    page.responses.settings_update = () => view(shelf('left'));
    await click('Left');
    expect(shown()).toEqual(['300', '860', '380', '380 px', '380 px']);
  });

  it('shows a size above the limit at the limit and writes it only when it is moved', async () => {
    page.responses.clipboard_overview = () =>
      overview({ horizontal: { min: 220, max: 670.2 }, vertical: { min: 300, max: 864 } });
    await open(shelf('top', 900));
    expect(slider().attributes('aria-valuetext')).toBe('670 px');
    expect(page.patches()).toEqual([]);
    await slider().setValue('660');
    await flushPromises();
    expect(page.patches()).toEqual([{ op: 'setShelfHeight', value: 660 }]);
  });
});

describe('keep history', () => {
  const body = (text: string) =>
    `Items older than ${text} will be deleted now. Pinned items stay. You can't undo this.`;

  it.each([
    ['forever to 30 days', null, '30', '30 days', 30],
    ['90 to 7 days', 90, '7', '7 days', 7],
    ['7 days to 1 day', 7, '1', '1 day', 1],
  ])('asks before it is shortened: %s', async (_name, retentionDays, choice, words, value) => {
    await open({ retentionDays });
    await keep().setValue(choice);
    expect(dialog().text()).toContain(body(words));
    expect(page.patches()).toEqual([]);
    page.responses.settings_update = () => view({ retentionDays: value });
    await click('Delete older items');
    expect(dialog().exists()).toBe(false);
    expect(page.patches()).toEqual([{ op: 'setRetentionDays', value }]);
    expect(keep().element.value).toBe(choice);
  });

  it.each([
    ['Cancel', () => click('Cancel')],
    ['Escape', () => dialog().trigger('keydown', { key: 'Escape' })],
  ])('keeps the old value after %s', async (_name, leave) => {
    await open({ retentionDays: null });
    await keep().setValue('30');
    await leave();
    expect(dialog().exists()).toBe(false);
    expect(keep().element.value).toBe('forever');
    expect(page.patches()).toEqual([]);
  });

  it('offers a stored value that is not in the list', async () => {
    await open({ retentionDays: 45 });
    expect(keep().element.value).toBe('45');
    expect(keepLabels()).toEqual(['1 day', '7 days', '30 days', '45 days', '90 days', 'Forever']);
  });
});

describe('blocked clipboard', () => {
  it('shows one notice that leads to the system settings until a read works again', async () => {
    page.responses.clipboard_overview = () => overview({ readDenied: true });
    await open();
    expect(status()).toHaveLength(1);
    expect(status()[0]).toContain('macOS is blocking Glintshot from reading the clipboard');
    await click('Open System Settings');
    expect(page.callsTo('open_pasteboard_settings')).toHaveLength(1);
    expect(page.alerts()).toEqual([]);
    page.responses.open_pasteboard_settings = () => {
      throw failure('unsupported');
    };
    await click('Open System Settings');
    expect(page.alerts()).toEqual(["This isn't supported on this system."]);
    await changed({ total: 12 });
    expect(status()).toEqual([]);
  });
});

describe('history state', () => {
  it('stays usable if the history cannot be read and recovers with the next change', async () => {
    page.responses.clipboard_overview = () => {
      throw failure('history-failed');
    };
    await open();
    expect(page.alerts()).toEqual([HISTORY_ERROR]);
    expect(disabled(CLEAR)).toBe(true);
    expect(slider().element.disabled).toBe(true);
    await toggle('Images').setValue(false);
    await flushPromises();
    expect(page.patches()).toHaveLength(1);
    expect(page.alerts()).toEqual([HISTORY_ERROR]);
    page.responses.clipboard_overview = () => overview();
    await changed({ total: 12 });
    expect(page.alerts()).toEqual([]);
    expect(disabled(CLEAR)).toBe(false);
    expect(slider().element.disabled).toBe(false);
  });

  it('a change that arrives before the first answer wins', async () => {
    const answer = held<ClipboardOverview>();
    page.responses.clipboard_overview = () => answer.promise;
    await open();
    await changed({ total: 0 });
    answer.settle(overview({ total: 12 }));
    await flushPromises();
    expect(disabled(CLEAR)).toBe(true);
  });
});

describe('clear history', () => {
  const box = () => dialog().get<HTMLInputElement>('input[type="checkbox"]');
  const deletes = (items: string) => `This deletes ${items} files. You can't undo this.`;

  it('counts what goes, with and without the kept items', async () => {
    page.responses.clipboard_overview = () => overview({ total: 3, pinned: 1, kept: 2 });
    await open();
    await click(CLEAR);
    expect(focusedName()).toBe('Cancel');
    expect(dialog().text()).toContain('Keep pinned items and sections (2)');
    expect(box().element.checked).toBe(true);
    expect(dialog().text()).toContain(deletes('1 item and its'));
    expect(dialog().text()).not.toContain(OLD_COPY);
    await box().setValue(false);
    expect(dialog().text()).toContain(deletes('3 items and their'));
    await click('Clear history');
    expect(page.callsTo('clipboard_clear')).toEqual([{ keepPinned: false }]);
  });

  it('has no checkbox if nothing is kept', async () => {
    page.responses.clipboard_overview = () => overview({ pinned: 0, kept: 0, oldCopy: true });
    await open();
    await click(CLEAR);
    expect(dialog().find('input').exists()).toBe(false);
    expect(dialog().text()).toContain(deletes('12 items and their'));
    expect(dialog().text()).toContain(OLD_COPY);
    await click('Clear history');
    expect(page.callsTo('clipboard_clear')).toEqual([{ keepPinned: false }]);
  });

  it('can clear an old copy alone, and nothing if there is none', async () => {
    page.responses.clipboard_overview = () => overview({ ...empty, oldCopy: true });
    await open();
    await click(CLEAR);
    expect(dialog().text()).toContain(OLD_COPY);
    expect(dialog().text()).not.toContain('This deletes');
    await click('Cancel');
    expect(focusedName()).toBe(CLEAR);
    await changed({});
    expect(disabled(CLEAR)).toBe(true);
  });

  it('holds the dialog while it clears, then says it is done for 4 seconds', async () => {
    const answer = held<ClipboardOverview>();
    page.responses.clipboard_clear = () => answer.promise;
    await open();
    await click(CLEAR);
    await box().setValue(false);
    await click('Clear history');
    expect([disabled('Cancel'), disabled('Clearing…')]).toEqual([true, true]);
    expect(box().element.disabled).toBe(true);
    await dialog().trigger('keydown', { key: 'Escape' });
    await changed({ total: 0 });
    expect(dialog().text()).toContain(deletes('12 items and their'));
    vi.useFakeTimers();
    answer.settle(overview(empty));
    await flushPromises();
    expect(dialog().exists()).toBe(false);
    expect(status()).toEqual(['History cleared']);
    expect(disabled(CLEAR)).toBe(true);
    expect(document.activeElement).not.toBe(document.body);
    await vi.advanceTimersByTimeAsync(3_999);
    expect(status()).toEqual(['History cleared']);
    await vi.advanceTimersByTimeAsync(1);
    expect(status()).toEqual([]);
  });

  it('keeps the dialog with the error if it fails, and a second try can work', async () => {
    page.responses.clipboard_clear = () => {
      throw failure('history-failed');
    };
    await open();
    await click(CLEAR);
    await click('Clear history');
    expect(dialog().get('[role="alert"]').text()).toBe(
      "Couldn't clear all of the history. Try again.",
    );
    expect(disabled('Clear history')).toBe(false);
    page.responses.clipboard_clear = () => overview({ total: 2, pinned: 2, kept: 2 });
    await click('Clear history');
    expect(dialog().exists()).toBe(false);
    expect(page.alerts()).toEqual([]);
    expect(page.callsTo('clipboard_clear')).toEqual([{ keepPinned: true }, { keepPinned: true }]);
  });
});

describe('excluded apps', () => {
  const rows = () => wrapper.findAll('[data-test="excluded"] li').map((row) => row.text());
  const removed = (...excludedApps: AppRefView[]) => {
    page.responses.settings_update = () => view({ excludedApps });
  };

  it('says that the list is empty', async () => {
    await open();
    expect(rows()).toEqual(['No apps are excluded']);
  });

  it('shows each app by name, with its id only on hover', async () => {
    await open({ excludedApps: [notes, bank] });
    expect(rows()).toEqual(['Notes', 'Bank']);
    expect(wrapper.text()).not.toContain(notes.id);
    expect(wrapper.find(`[title="${notes.id}"]`).exists()).toBe(true);
  });

  it('moves the focus to the next app, and to the add button after the last one', async () => {
    await open({ excludedApps: [notes, bank] });
    removed(bank);
    await click('Remove Notes');
    expect(rows()).toEqual(['Bank']);
    expect(focusedName()).toBe('Remove Bank');
    removed();
    await click('Remove Bank');
    expect(focusedName()).toBe(ADD);
  });

  it('keeps the row and shows the error if it cannot be removed', async () => {
    await open({ excludedApps: [notes, bank] });
    page.reject({ code: 'internal' });
    await click('Remove Notes');
    expect(rows()).toEqual(['Notes', 'Bank']);
    expect(page.alerts()).toEqual(['Something went wrong.']);
    expect(focusedName()).toBe('Remove Notes');
  });

  it.each([
    [FULL - 1, false],
    [FULL, true],
  ])('with %i apps the list is full: %s', async (count, full) => {
    const excludedApps = Array.from({ length: count }, (_, n) => ({ id: `app.${n}`, name: 'App' }));
    await open({ excludedApps });
    expect(disabled(ADD)).toBe(full);
    expect(wrapper.text().includes('The list is full. Remove an app to add another.')).toBe(full);
  });
});

describe('add an app', () => {
  const picks = () =>
    dialog()
      .findAll('li button')
      .map((pick) => [pick.text(), pick.attributes('aria-disabled') ?? null]);
  const running = (...apps: AppRefView[]) => {
    page.responses.running_apps = () => apps;
  };
  const dialogError = () => dialog().get('[role="alert"]').text();

  async function openDialog(clipboard: Partial<Clipboard> = {}): Promise<void> {
    await open(clipboard);
    await click(ADD);
  }

  async function pick(name: string): Promise<void> {
    const found = dialog()
      .findAll('li button')
      .find((item) => item.text().startsWith(name));
    if (!found) throw new Error(`no app named ${name}`);
    await found.trigger('click');
    await flushPromises();
  }

  it('shows placeholders, then the running apps, and adds the chosen one', async () => {
    const answer = held<AppRefView[]>();
    page.responses.running_apps = () => answer.promise;
    await openDialog({ excludedApps: [bank] });
    expect(dialog().findAll('li')).toHaveLength(4);
    expect(dialog().get('ul').attributes('aria-busy')).toBe('true');
    expect(focusedName()).toBe(OTHER);
    answer.settle([bank, mail]);
    await flushPromises();
    expect(picks()).toEqual([
      ['BankAdded', 'true'],
      ['Mail', null],
    ]);
    expect(missingAccessibleNames(dialog().element)).toEqual([]);
    await pick('Bank');
    expect(page.patches()).toEqual([]);
    page.responses.settings_update = () => view({ excludedApps: [bank, mail] });
    await pick('Mail');
    expect(page.patches()).toEqual([{ op: 'addExcludedApp', value: mail }]);
    expect(dialog().exists()).toBe(false);
    expect(page.has('Remove Mail')).toBe(true);
    expect(focusedName()).toBe(ADD);
  });

  it('says that no other app is running', async () => {
    running();
    await openDialog();
    expect(dialog().text()).toContain('No other apps are running');
  });

  it('can try again after the list failed', async () => {
    page.responses.running_apps = () => {
      throw failure('internal');
    };
    await openDialog();
    expect(dialogError()).toBe("Couldn't list the running apps.");
    running(mail);
    await click('Try again');
    expect(picks()).toEqual([['Mail', null]]);
    expect(dialog().element.contains(document.activeElement)).toBe(true);
  });

  it.each([
    ['limit-reached', 'The list is full. Remove an app to add another.'],
    ['internal', 'Something went wrong.'],
  ] as const)('stays open with the reason if an app is refused: %s', async (code, text) => {
    running(mail);
    await openDialog();
    page.reject({ code });
    await pick('Mail');
    expect(page.alerts()).toEqual([text]);
    expect(dialogError()).toBe(text);
    expect(picks()).toEqual([['Mail', null]]);
  });

  it('adds an app from the file chooser', async () => {
    running(mail);
    await openDialog();
    page.responses.pick_excluded_app = () => view({ excludedApps: [notes] });
    await click(OTHER);
    expect(dialog().exists()).toBe(false);
    expect(page.has('Remove Notes')).toBe(true);
    expect(page.patches()).toEqual([]);
  });

  it('opens one file chooser at a time', async () => {
    const answer = held<SettingsView>();
    running(mail);
    await openDialog();
    page.responses.pick_excluded_app = () => answer.promise;
    await click(OTHER);
    await click(OTHER);
    await pick('Mail');
    expect(page.callsTo('pick_excluded_app')).toHaveLength(1);
    expect(page.patches()).toEqual([]);
  });

  it.each([
    ['a cancelled chooser', failure('dialog-cancelled'), []],
    [
      'a file that is no app',
      failure('invalid-input', 'settings.clipboard.notAnApp'),
      ["That file isn't an app."],
    ],
    ['a full list', failure('limit-reached'), ['The list is full. Remove an app to add another.']],
  ])('stays open after %s', async (_name, error, alerts) => {
    running(mail);
    await openDialog();
    page.responses.pick_excluded_app = () => {
      throw error;
    };
    await click(OTHER);
    expect(dialog().exists()).toBe(true);
    expect(page.alerts()).toEqual(alerts);
    expect(page.callsTo('report_frontend_error')).toEqual([]);
  });

  it.each([
    ['arrives', (answer: ReturnType<typeof held<AppRefView[]>>) => answer.settle([mail])],
    [
      'fails',
      (answer: ReturnType<typeof held<AppRefView[]>>) => answer.refuse(failure('internal')),
    ],
  ])('ignores a list that %s after the dialog was closed', async (_name, finish) => {
    const answer = held<AppRefView[]>();
    page.responses.running_apps = () => answer.promise;
    await openDialog();
    await click('Cancel');
    finish(answer);
    await flushPromises();
    expect(dialog().exists()).toBe(false);
    expect(page.alerts()).toEqual([]);
    expect(page.patches()).toEqual([]);
  });
});
