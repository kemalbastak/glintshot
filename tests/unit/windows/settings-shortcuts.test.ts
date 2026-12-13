import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { flushPromises, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { SettingsPatchView, SettingsView } from '../../../src/ipc/types';
import { missingAccessibleNames } from '../../setup/a11y';
import { settingsView } from '../../setup/settings';
import { settingsWindow } from '../../setup/settings-window';

const rustDefaults = (
  JSON.parse(
    readFileSync(
      resolve(import.meta.dirname, '../../../src-tauri/tests/fixtures/ipc/settings_view.json'),
      'utf8',
    ),
  ) as SettingsView[]
)[0] as SettingsView;

const AREA = 'Change shortcut for Capture area';
const WINDOW = 'Change shortcut for Capture window';
const RECT = 'Change shortcut for Rectangle';

let page: ReturnType<typeof settingsWindow>;
let wrapper: VueWrapper;

beforeEach(() => {
  page = settingsWindow();
});

afterEach(() => {
  vi.useRealTimers();
  page.close();
});

async function open(
  ...args: Parameters<typeof page.open> extends [string, ...infer R] ? R : never
) {
  wrapper = await page.open('#shortcuts', ...args);
}

type Held = Partial<Pick<KeyboardEventInit, 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>>;

function key(type: 'keydown' | 'keyup', code: string, held: Held & { repeat?: boolean } = {}) {
  const name = code === 'Escape' ? 'Escape' : 'Unidentified';
  const init = { key: name, code, ...held, bubbles: true, cancelable: true };
  const event = new KeyboardEvent(type, init);
  (document.activeElement ?? document.body).dispatchEvent(event);
  return event;
}

async function press(code: string, held: Held = {}): Promise<void> {
  key('keydown', code, held);
  await flushPromises();
}

async function record(name: string): Promise<void> {
  await page.button(name).trigger('click');
  await flushPromises();
}

const cap = (name: string) => page.button(name).text();
const rows = (section: number) =>
  wrapper
    .findAll('section')
    [section]?.findAll('[data-test="row"]')
    .map((row) => [row.get('.row__label').text(), row.get('kbd').text()]) ?? [];

describe('shortcut list', () => {
  it('shows the eight global shortcuts in order with macOS symbols', async () => {
    await open(rustDefaults);
    expect(rows(0)).toEqual([
      ['Capture area', '⌘⇧D'],
      ['Capture window', '⌥⇧2'],
      ['Capture full screen', '⌥⇧3'],
      ['Recapture last area', '⌥⇧4'],
      ['Capture text (OCR)', '⌥⇧5'],
      ['Clipboard history', '⌘⇧V'],
      ['Open recent captures', 'Assign shortcut'],
      ['Paste next from queue', '⌥⌘V'],
    ]);
  });

  it('shows Turkish names and the values of Windows', async () => {
    await open(rustDefaults, { platform: 'windows', locale: 'tr' });
    expect(rows(0)).toEqual([
      ['Alan yakala', 'Ctrl+Shift+D'],
      ['Pencere yakala', 'Kısayol ata'],
      ['Tam ekran yakala', 'Kısayol ata'],
      ['Son alanı tekrar yakala', 'Kısayol ata'],
      ['Metni yakala (OCR)', 'Kısayol ata'],
      ['Pano geçmişi', 'Ctrl+Shift+V'],
      ['Son çekimleri aç', 'Kısayol ata'],
      ['Sıradakini yapıştır', 'Kısayol ata'],
    ]);
  });

  it('says which shortcuts do not work yet', async () => {
    await open(rustDefaults);
    const notes = wrapper
      .findAll('section')[0]
      ?.findAll('[data-test="row"]')
      .map((row) => (row.find('.row__help').exists() ? row.get('.row__help').text() : null));
    expect(notes).toEqual([
      null,
      null,
      null,
      null,
      'Works from version 0.3',
      'Works from version 0.4',
      'Not active yet',
      'Works from version 0.4',
    ]);
  });

  it('shows the twelve tool keys', async () => {
    await open(rustDefaults);
    expect(rows(1)).toEqual([
      ['Arrow', 'A'],
      ['Rectangle', 'R'],
      ['Ellipse', 'E'],
      ['Line', 'L'],
      ['Pen', 'P'],
      ['Text', 'T'],
      ['Mosaic', 'M'],
      ['Highlighter', 'H'],
      ['Numbered step', 'N'],
      ['Crop', 'C'],
      ['Select', 'V'],
      ['Insert image', 'I'],
    ]);
  });

  it('every value is a button that names what it changes', async () => {
    await open(rustDefaults);
    const names = wrapper
      .findAll('[data-test="row"] button')
      .map((button) => button.attributes('aria-label'));
    expect(names).toHaveLength(20);
    expect(new Set(names).size).toBe(20);
    expect(names.every((name) => name?.startsWith('Change shortcut for '))).toBe(true);
    const described = page.button(AREA).attributes('aria-describedby') ?? '';
    expect(document.getElementById(described)?.textContent?.trim()).toBe('⌘⇧D');
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
  });

  it('writes nothing when it opens', async () => {
    await open(rustDefaults);
    expect(page.patches()).toEqual([]);
    expect(page.recordingCalls()).toEqual([]);
  });
});

describe('recording a shortcut', () => {
  it('shows the held keys and stores the combination', async () => {
    await open();
    await record(AREA);
    expect(cap(AREA)).toBe('Press the keys…');
    expect(page.button(AREA).classes()).toContain('cap--recording');
    expect(document.activeElement).toBe(page.button(AREA).element);
    await press('MetaLeft', { metaKey: true });
    expect(cap(AREA)).toBe('⌘');
    await press('ShiftLeft', { metaKey: true, shiftKey: true });
    expect(cap(AREA)).toBe('⌘⇧');
    key('keyup', 'ShiftLeft', { metaKey: true });
    await flushPromises();
    expect(cap(AREA)).toBe('⌘');
    expect(page.patches()).toEqual([]);

    page.responses.settings_update = () =>
      settingsView({ shortcuts: { captureArea: { mac: 'Cmd+Ctrl+X', win: null } } });
    await press('KeyX', { metaKey: true, ctrlKey: true });
    expect(page.patches()).toEqual([
      {
        op: 'setShortcut',
        value: { id: 'captureArea', accelerator: 'Cmd+Ctrl+X', acceptReserved: false },
      },
    ]);
    expect(cap(AREA)).toBe('⌃⌘X');
    expect(page.recordingCalls()).toEqual([true, false]);
    expect(page.alerts()).toEqual([]);
  });

  it('shows the new combination while it is being saved and takes no second one', async () => {
    await open();
    let finish: (view: SettingsView) => void = () => undefined;
    page.responses.settings_update = () => new Promise((done) => (finish = done));
    await record(AREA);
    await press('KeyX', { metaKey: true });
    expect(cap(AREA)).toBe('⌘X');
    await record(WINDOW);
    await press('KeyY', { metaKey: true });
    expect(cap(WINDOW)).toBe('Assign shortcut');
    expect(page.patches()).toHaveLength(1);
    expect(page.recordingCalls()).toEqual([true, false]);

    finish(settingsView({ shortcuts: { captureArea: { mac: 'Cmd+X', win: null } } }));
    await flushPromises();
    expect(cap(AREA)).toBe('⌘X');
    await record(WINDOW);
    expect(cap(WINDOW)).toBe('Press the keys…');
  });

  it('Backspace takes the shortcut away', async () => {
    await open();
    page.responses.settings_update = () =>
      settingsView({ shortcuts: { captureArea: { mac: null, win: null } } });
    await record(AREA);
    await press('Backspace');
    expect(page.patches()).toEqual([
      { op: 'setShortcut', value: { id: 'captureArea', accelerator: null, acceptReserved: false } },
    ]);
    expect(cap(AREA)).toBe('Assign shortcut');
    expect(page.button(AREA).classes()).toContain('cap--unassigned');
  });

  it('keeps every key from the page, ignores repeats and lets go afterwards', async () => {
    await open();
    expect(key('keydown', 'KeyX', { metaKey: true }).defaultPrevented).toBe(false);
    await record(AREA);
    const pageKeys = vi.fn();
    wrapper.element.addEventListener('keydown', pageKeys);
    expect(key('keydown', 'Enter', { repeat: true }).defaultPrevented).toBe(true);
    await flushPromises();
    expect(cap(AREA)).toBe('Press the keys…');
    expect(key('keydown', 'Tab', { metaKey: true }).defaultPrevented).toBe(true);
    expect(pageKeys).not.toHaveBeenCalled();
    await flushPromises();
    expect(key('keydown', 'Tab').defaultPrevented).toBe(false);
    expect(pageKeys).toHaveBeenCalledTimes(1);
  });

  it.each<[string, () => unknown]>([
    ['Esc', () => press('Escape')],
    ['the cancel button', () => page.button('Cancel recording').trigger('click')],
    ['another app coming to the front', () => window.dispatchEvent(new Event('blur'))],
    ['a click elsewhere', () => page.button(AREA).element.blur()],
    ['another tab', () => page.button('General').trigger('click')],
    [
      'a tab asked for by the tray',
      () => page.events.emitTo('settings', 'settings:show-tab', { tab: 'editor' }),
    ],
  ])('%s ends the recording and keeps the old shortcut', async (_name, leave) => {
    await open();
    await record(AREA);
    expect(page.recordingCalls()).toEqual([true]);
    await leave();
    await flushPromises();
    expect(page.recordingCalls()).toEqual([true, false]);
    expect(page.has('Cancel recording')).toBe(false);
    await press('KeyX', { metaKey: true });
    expect(page.patches()).toEqual([]);
    await page.button('Shortcuts').trigger('click');
    expect(cap(AREA)).toBe('⌘⇧D');
  });

  it('closing the page ends the recording', async () => {
    await open();
    await record(AREA);
    wrapper.unmount();
    await flushPromises();
    expect(page.recordingCalls()).toEqual([true, false]);
    key('keydown', 'KeyX', { metaKey: true });
    await flushPromises();
    expect(page.patches()).toEqual([]);
  });

  it('starting on another row leaves the first one as it was', async () => {
    await open();
    await record(AREA);
    await record(WINDOW);
    expect(cap(AREA)).toBe('⌘⇧D');
    expect(cap(WINDOW)).toBe('Press the keys…');
    expect(page.recordingCalls().at(-1)).toBe(true);
    await press('KeyX', { metaKey: true });
    expect(page.patches().map((patch) => 'value' in patch && patch.value)).toEqual([
      { id: 'captureWindow', accelerator: 'Cmd+X', acceptReserved: false },
    ]);
  });

  it('tells the app about the end of a recording only after its start arrived', async () => {
    await open();
    let started: (done: null) => void = () => undefined;
    page.responses.shortcut_recording = ({ active }) =>
      active ? new Promise((done) => (started = done)) : null;
    await record(AREA);
    await press('Escape');
    expect(page.recordingCalls()).toEqual([true]);
    started(null);
    await flushPromises();
    expect(page.recordingCalls()).toEqual([true, false]);
  });

  it('does not record while the shortcuts of the app still fire', async () => {
    await open();
    page.responses.shortcut_recording = ({ active }) => {
      if (active) throw { code: 'internal', messageKey: 'error.internal', params: {} };
      return null;
    };
    await record(AREA);
    expect(cap(AREA)).toBe('⌘⇧D');
    expect(page.recordingCalls()).toEqual([true, false]);
    expect(page.callsTo('report_frontend_error')).toEqual([
      { code: 'internal', where: 'settings' },
    ]);
  });

  it('records at the next click after a start was refused', async () => {
    await open();
    page.responses.shortcut_recording = ({ active }) => {
      if (active) throw { code: 'invalid-input', messageKey: 'error.internal', params: {} };
      return null;
    };
    await record(AREA);
    expect(cap(AREA)).toBe('⌘⇧D');
    page.responses.shortcut_recording = () => null;
    await record(AREA);
    expect(cap(AREA)).not.toBe('⌘⇧D');
    expect(page.recordingCalls()).toEqual([true, false, true]);
  });
});

describe('a shortcut that cannot be taken', () => {
  it.each([
    [
      'no modifier',
      { code: 'shortcut-needs-modifier', messageKey: 'shortcuts.error.needsModifier' },
      'Add ⌘, Ctrl or Alt',
    ],
    [
      'a duplicate',
      {
        code: 'shortcut-duplicate',
        messageKey: 'shortcuts.error.duplicate',
        params: { id: 'recaptureLast' },
      },
      'Already used by Recapture last area',
    ],
    [
      'another app',
      { code: 'shortcut-in-use', messageKey: 'shortcuts.error.inUse' },
      'Already in use by another app',
    ],
  ] as const)('explains %s in its row and keeps the old one', async (_name, error, message) => {
    await open();
    page.reject(error);
    await record(AREA);
    await press('KeyX', { shiftKey: true });
    expect(page.alerts()).toEqual([message]);
    const row = page.button(AREA).element.closest('[data-test="row"]');
    expect(row?.querySelector('[role="alert"]')?.textContent).toBe(message);
    expect(cap(AREA)).toBe('⌘⇧D');
    expect(page.recordingCalls()).toEqual([true, false]);
    expect(page.callsTo('report_frontend_error')).toEqual([]);

    await record(AREA);
    expect(page.alerts()).toEqual([]);
  });

  it.each([
    ['en', 'Change shortcut for Capture area', 'Add Win, Ctrl or Alt'],
    ['tr', 'Alan yakala kısayolunu değiştir', 'Win, Ctrl veya Alt ekle'],
  ] as const)('names the modifiers of Windows in %s', async (locale, name, message) => {
    await open(undefined, { platform: 'windows', locale });
    page.reject({
      code: 'shortcut-needs-modifier',
      messageKey: 'shortcuts.error.needsModifier',
    });
    await record(name);
    await press('KeyX', { shiftKey: true });
    expect(page.alerts()).toEqual([message]);
  });

  it('Esc takes the explanation away', async () => {
    await open();
    page.reject({ code: 'shortcut-in-use', messageKey: 'shortcuts.error.inUse' });
    await record(AREA);
    await press('KeyX', { metaKey: true });
    expect(page.alerts()).toHaveLength(1);
    await press('Escape');
    expect(page.alerts()).toEqual([]);
    expect(page.patches()).toHaveLength(1);
  });

  it('a system shortcut is stored only after "Use anyway"', async () => {
    await open();
    page.reject({ code: 'shortcut-reserved', messageKey: 'shortcuts.warning.reserved' });
    await record(AREA);
    await press('Digit4', { metaKey: true, shiftKey: true });
    expect(cap(AREA)).toBe('⌘⇧4');
    expect(page.button(AREA).classes()).toContain('cap--warning');
    expect(wrapper.get('.row__warning').text()).toContain('Conflicts with a system shortcut');
    expect(page.recordingCalls()).toEqual([true, false]);
    (page.button('Use anyway').element as HTMLElement).focus();
    await flushPromises();

    page.responses.settings_update = () =>
      settingsView({ shortcuts: { captureArea: { mac: 'Cmd+Shift+4', win: null } } });
    await page.button('Use anyway').trigger('click');
    await flushPromises();
    expect(page.patches().map((patch) => 'value' in patch && patch.value)).toEqual([
      { id: 'captureArea', accelerator: 'Cmd+Shift+4', acceptReserved: false },
      { id: 'captureArea', accelerator: 'Cmd+Shift+4', acceptReserved: true },
    ]);
    expect(cap(AREA)).toBe('⌘⇧4');
    expect(wrapper.find('.row__warning').exists()).toBe(false);
    expect(document.activeElement).toBe(page.button(AREA).element);
  });

  it.each<[string, () => unknown]>([
    ['the cancel button', () => page.button('Cancel recording').trigger('click')],
    ['Esc', () => press('Escape')],
  ])('%s drops a system shortcut', async (_name, drop) => {
    await open();
    page.reject({ code: 'shortcut-reserved', messageKey: 'shortcuts.warning.reserved' });
    await record(AREA);
    await press('Digit4', { metaKey: true, shiftKey: true });
    (page.button('Use anyway').element as HTMLElement).focus();
    await drop();
    await flushPromises();
    expect(cap(AREA)).toBe('⌘⇧D');
    expect(page.has('Use anyway')).toBe(false);
    expect(document.activeElement).toBe(page.button(AREA).element);
    expect(page.patches()).toHaveLength(1);
  });

  it('names the other row when its shortcut is pressed', async () => {
    await open();
    await record(AREA);
    page.events.emitTo('settings', 'shortcut:pressed', { id: 'captureFull' });
    await flushPromises();
    expect(page.alerts()).toEqual(['Already used by Capture full screen']);
    expect(page.recordingCalls()).toEqual([true, false]);
    expect(page.patches()).toEqual([]);
  });

  it('keeps the shortcut when its own combination is pressed', async () => {
    await open();
    await record(AREA);
    page.events.emitTo('settings', 'shortcut:pressed', { id: 'captureArea' });
    await flushPromises();
    expect(page.alerts()).toEqual([]);
    expect(cap(AREA)).toBe('⌘⇧D');
    expect(page.recordingCalls()).toEqual([true, false]);
  });
});

describe('tool keys', () => {
  it('stores one key', async () => {
    await open();
    await record(RECT);
    page.responses.settings_update = () => {
      const view = settingsView();
      view.settings.shortcuts.tools.rect = 'Q';
      return view;
    };
    await press('KeyQ');
    expect(page.patches()).toEqual([{ op: 'setToolKey', value: { tool: 'rect', key: 'Q' } }]);
    expect(cap(RECT)).toBe('Q');
    expect(page.recordingCalls()).toEqual([true, false]);
  });

  it('names the tool that already has the key', async () => {
    await open();
    page.reject({
      code: 'tool-key-duplicate',
      messageKey: 'shortcuts.error.toolDuplicate',
      params: { tool: 'highlight' },
    });
    await record(RECT);
    await press('KeyH');
    expect(page.alerts()).toEqual(['Already used by Highlighter']);
    expect(cap(RECT)).toBe('R');
  });

  it.each([
    [
      'a global shortcut',
      () => page.events.emitTo('settings', 'shortcut:pressed', { id: 'captureArea' }),
    ],
    ['a combination', () => press('KeyQ', { metaKey: true })],
  ])('refuses %s', async (_name, use) => {
    await open();
    page.reject({ code: 'tool-key-invalid', messageKey: 'shortcuts.error.toolKey' });
    await record(RECT);
    await use();
    await flushPromises();
    expect(page.alerts()).toEqual(['Use one letter or digit']);
    expect(cap(RECT)).toBe('R');
  });
});

describe('reset to defaults', () => {
  const changed = settingsView({ shortcuts: { captureArea: { mac: 'Cmd+X', win: null } } });
  const ops = (): Array<SettingsPatchView['op']> => page.patches().map(({ op }) => op);

  async function reset(): Promise<void> {
    await page.button('Reset to defaults').trigger('click');
    await vi.advanceTimersByTimeAsync(0);
  }

  beforeEach(() => void vi.useFakeTimers());

  async function openChanged(): Promise<void> {
    const opened = page.open('#shortcuts', changed);
    await vi.advanceTimersByTimeAsync(0);
    wrapper = await opened;
  }

  it('resets at once and can be undone for 8 seconds', async () => {
    await openChanged();
    await reset();
    expect(page.patches()).toEqual([{ op: 'resetShortcuts' }]);
    expect(cap(AREA)).toBe('⌘⇧D');
    expect(wrapper.get('[role="status"]').text()).toContain('Shortcuts were reset');
    await vi.advanceTimersByTimeAsync(7_999);
    expect(page.has('Undo')).toBe(true);

    page.responses.settings_update = () => changed;
    await page.button('Undo').trigger('click');
    await vi.advanceTimersByTimeAsync(0);
    expect(page.patches()[1]).toEqual({
      op: 'restoreShortcuts',
      value: changed.settings.shortcuts,
    });
    expect(cap(AREA)).toBe('⌘X');
    expect(page.has('Undo')).toBe(false);
    expect(document.activeElement).toBe(page.button('Reset to defaults').element);
  });

  it('does nothing while a recorded shortcut is being saved', async () => {
    await openChanged();
    let finish: (view: SettingsView) => void = () => undefined;
    page.responses.settings_update = () => new Promise((done) => (finish = done));
    await page.button(AREA).trigger('click');
    key('keydown', 'KeyY', { metaKey: true });
    await vi.advanceTimersByTimeAsync(0);
    await reset();
    finish(settingsView({ shortcuts: { captureArea: { mac: 'Cmd+Y', win: null } } }));
    await vi.advanceTimersByTimeAsync(0);
    expect(ops()).toEqual(['setShortcut']);
    expect(cap(AREA)).toBe('⌘Y');
  });

  it('takes the explanation of a refused shortcut away', async () => {
    await openChanged();
    page.reject({ code: 'shortcut-in-use', messageKey: 'shortcuts.error.inUse' });
    await page.button(AREA).trigger('click');
    key('keydown', 'KeyY', { metaKey: true });
    await vi.advanceTimersByTimeAsync(0);
    expect(page.alerts()).toHaveLength(1);
    page.responses.settings_update = () => settingsView();
    await reset();
    expect(page.alerts()).toEqual([]);
  });

  it('the offer ends after 8 seconds', async () => {
    await openChanged();
    await reset();
    await vi.advanceTimersByTimeAsync(8_000);
    expect(page.has('Undo')).toBe(false);
    expect(wrapper.get('[role="status"]').text()).toBe('');
  });

  it('a second reset still brings the first shortcuts back and starts the time again', async () => {
    await openChanged();
    await reset();
    await vi.advanceTimersByTimeAsync(5_000);
    await reset();
    await vi.advanceTimersByTimeAsync(5_000);
    await page.button('Undo').trigger('click');
    await vi.advanceTimersByTimeAsync(0);
    expect(ops()).toEqual(['resetShortcuts', 'resetShortcuts', 'restoreShortcuts']);
    expect(page.patches()[2]).toMatchObject({ value: { captureArea: { mac: 'Cmd+X' } } });
  });

  it('the offer ends when a new shortcut is recorded', async () => {
    await openChanged();
    await reset();
    await page.button(WINDOW).trigger('click');
    await vi.advanceTimersByTimeAsync(0);
    expect(page.has('Undo')).toBe(false);
  });

  it('offers nothing and explains why when the reset fails', async () => {
    await openChanged();
    page.reject({ code: 'internal' });
    await reset();
    expect(page.has('Undo')).toBe(false);
    expect(page.alerts()).toEqual(['Something went wrong.']);
    expect(cap(AREA)).toBe('⌘X');
  });

  it.each([
    [
      'tool',
      'tool-key-duplicate',
      'shortcuts.error.toolDuplicate',
      { tool: 'highlight' },
      'Already used by Highlighter',
    ],
    [
      'shortcut',
      'shortcut-duplicate',
      'shortcuts.error.duplicate',
      { id: 'recaptureLast' },
      'Already used by Recapture last area',
    ],
  ] as const)(
    'names the %s that stands in the way of the undo on the General tab too',
    async (_name, code, messageKey, params, message) => {
      await openChanged();
      await reset();
      let refuse: (error: unknown) => void = () => undefined;
      page.responses.settings_update = () => new Promise((_done, fail) => (refuse = fail));
      await page.button('Undo').trigger('click');
      await page.button('General').trigger('click');
      refuse({ code, messageKey, params });
      await vi.advanceTimersByTimeAsync(0);
      expect(page.alerts()).toEqual([message]);
    },
  );

  it('keeps the offer when the undo fails and names what is in the way', async () => {
    await openChanged();
    await reset();
    page.reject({
      code: 'tool-key-duplicate',
      messageKey: 'shortcuts.error.toolDuplicate',
      params: { tool: 'highlight' },
    });
    await page.button('Undo').trigger('click');
    await vi.advanceTimersByTimeAsync(0);
    expect(page.has('Undo')).toBe(true);
    expect(page.alerts()).toEqual(['Already used by Highlighter']);
  });

  it('keeps the offer when the undo fails', async () => {
    await openChanged();
    await reset();
    page.reject({ code: 'internal' });
    await page.button('Undo').trigger('click');
    await vi.advanceTimersByTimeAsync(0);
    expect(page.has('Undo')).toBe(true);
    expect(page.alerts()).toEqual(['Something went wrong.']);
  });
});
