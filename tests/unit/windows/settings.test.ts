import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { clearMocks } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { createPinia } from 'pinia';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';
import { createAppI18n } from '../../../src/i18n';
import type { CommandErrorView, SettingsPatchView, SettingsView } from '../../../src/ipc/types';
import { useSettingsStore } from '../../../src/stores/settings';
import { providePlatform } from '../../../src/windows/platform';
import SettingsApp from '../../../src/windows/settings/SettingsApp.vue';
import { missingAccessibleNames } from '../../setup/a11y';
import { settingsView } from '../../setup/settings';
import { routeTauriEvents } from '../../setup/tauri-events';

const rustDefaults = (
  JSON.parse(
    readFileSync(
      resolve(import.meta.dirname, '../../../src-tauri/tests/fixtures/ipc/settings_view.json'),
      'utf8',
    ),
  ) as SettingsView[]
)[0] as SettingsView;

const launchFailed: CommandErrorView = {
  code: 'autostart-failed',
  messageKey: 'settings.general.launchError',
  params: {},
};
const LAUNCH_ERROR = "Couldn't change the login item. The previous setting was kept.";

const command = vi.fn<(name: string, args: Record<string, unknown>) => unknown>();
const callsTo = (name: string) =>
  command.mock.calls.filter(([called]) => called === name).map(([, args]) => args);

let wrapper: VueWrapper;
let events: ReturnType<typeof routeTauriEvents>;
let responses: Record<string, (args: Record<string, unknown>) => unknown>;

beforeEach(() => {
  responses = { settings_get: () => settingsView(), settings_update: () => settingsView() };
  command.mockReset().mockImplementation((name, args) => responses[name]?.(args) ?? null);
  events = routeTauriEvents('settings', command);
});

afterEach(() => {
  wrapper.unmount();
  clearMocks();
  vi.restoreAllMocks();
});

async function open(view: SettingsView = settingsView()): Promise<void> {
  responses.settings_get = () => view;
  wrapper = mount(SettingsApp, {
    global: { plugins: [createPinia(), createAppI18n('en'), providePlatform('macos')] },
    attachTo: document.body,
  });
  await flushPromises();
}

const reject = (error: CommandErrorView) => () => {
  throw error;
};

function toggle(label: string) {
  const found = wrapper.findAll('label').find((l) => l.text() === label);
  if (!found) throw new Error(`no toggle labelled ${label}`);
  return found.get<HTMLInputElement>('input');
}

const select = (label: string) => wrapper.get<HTMLSelectElement>(`select[aria-label="${label}"]`);
const pattern = () => wrapper.get<HTMLInputElement>('input[type="text"]');
const alerts = () => wrapper.findAll('[role="alert"]').map((alert) => alert.text());

function button(name: string) {
  const found = wrapper.findAll('button').find((b) => b.text() === name);
  if (!found) throw new Error(`no button named ${name}`);
  return found;
}

describe('settings general tab', () => {
  it('defaults-match', async () => {
    await open(rustDefaults);
    const checked = (label: string) => toggle(label).element.checked;
    expect({
      copyToClipboard: checked('Copy to clipboard automatically'),
      showQuickCard: checked('Show preview card'),
      shutterEffect: checked('Show shutter animation'),
      playSound: checked('Play shutter sound'),
      launchAtLogin: checked('Launch at login'),
      format: select('File format').element.value,
      language: select('App language').element.value,
      pattern: pattern().element.value,
    }).toEqual({
      copyToClipboard: true,
      showQuickCard: true,
      shutterEffect: true,
      playSound: false,
      launchAtLogin: true,
      format: 'png',
      language: 'system',
      pattern: 'Glintshot {date} {time}',
    });
    expect(wrapper.get('[data-test="folder"]').text()).toBe('~/Pictures/Glintshot');
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
  });

  it('gives the unabbreviated save folder on hover and to assistive technology', async () => {
    await open(rustDefaults);
    const shown = wrapper.get('[data-test="folder"]');
    expect(shown.attributes('title')).toBe('/Users/me/Pictures/Glintshot');
    expect(shown.attributes('aria-hidden')).toBe('true');
    expect(wrapper.get('[data-test="folder-full"]').text()).toBe('/Users/me/Pictures/Glintshot');
  });

  it.each<[string, () => Promise<unknown>, SettingsPatchView]>([
    [
      'copy to clipboard',
      () => toggle('Copy to clipboard automatically').setValue(false),
      { op: 'setCopyToClipboard', value: false },
    ],
    [
      'preview card',
      () => toggle('Show preview card').setValue(false),
      { op: 'setShowQuickCard', value: false },
    ],
    [
      'shutter animation',
      () => toggle('Show shutter animation').setValue(false),
      { op: 'setShutterEffect', value: false },
    ],
    [
      'shutter sound',
      () => toggle('Play shutter sound').setValue(true),
      { op: 'setPlaySound', value: true },
    ],
    [
      'launch at login',
      () => toggle('Launch at login').setValue(false),
      { op: 'setLaunchAtLogin', value: false },
    ],
    ['format', () => select('File format').setValue('webp'), { op: 'setFormat', value: 'webp' }],
    ['language', () => select('App language').setValue('tr'), { op: 'setLanguage', value: 'tr' }],
    [
      'pattern',
      () => pattern().setValue('Shot {n}'),
      { op: 'setFilenamePattern', value: 'Shot {n}' },
    ],
  ])('each-control-persists-once: %s', async (_name, change, patch) => {
    await open();
    await change();
    await flushPromises();
    expect(callsTo('settings_update')).toEqual([{ patch }]);
  });

  it('language-list-system-en-tr', async () => {
    await open(settingsView({ systemLanguageName: 'Türkçe' }));
    const options = select('App language').findAll('option');
    expect(options.map((o) => [o.attributes('value'), o.text()])).toEqual([
      ['system', 'System language (Türkçe)'],
      ['en', 'English'],
      ['tr', 'Türkçe'],
    ]);
  });

  it('selects the language in use when the stored tag has no own entry', async () => {
    await open(settingsView({ general: { language: 'de-DE' }, resolvedLocale: 'en' }));
    expect(select('App language').element.value).toBe('en');
  });

  it('empty-pattern-inline-error', async () => {
    await open();
    responses.settings_update = reject({
      code: 'settings-invalid',
      messageKey: 'error.settings-invalid',
      params: {},
    });
    await pattern().setValue('');
    await flushPromises();
    expect(alerts()).toEqual(['Enter a file name with at least one valid character']);
    expect(pattern().attributes('aria-invalid')).toBe('true');
    expect(useSettingsStore().view?.settings.general.save.filenamePattern).toBe(
      'Glintshot {date} {time}',
    );

    responses.settings_update = () =>
      settingsView({
        general: { save: { folder: '/x/Glintshot', format: 'png', filenamePattern: 'Shot' } },
      });
    await pattern().setValue('Shot');
    await flushPromises();
    expect(alerts()).toEqual([]);
    expect(pattern().attributes('aria-invalid')).toBe('false');
  });

  it('keeps the rejected text and its error while other settings change', async () => {
    await open();
    responses.settings_update = reject({
      code: 'settings-invalid',
      messageKey: 'error.settings-invalid',
      params: {},
    });
    await pattern().setValue('');
    await flushPromises();
    responses.settings_update = () => settingsView();
    await toggle('Play shutter sound').setValue(true);
    await flushPromises();
    expect(pattern().element.value).toBe('');
    expect(alerts()).toEqual(['Enter a file name with at least one valid character']);
  });

  it('says that the shutter animation is not shown while the system reduces motion', async () => {
    const help = 'Not shown while your system is set to reduce motion.';
    const motion = Object.assign(new EventTarget(), { matches: false });
    const asked = vi.spyOn(window, 'matchMedia').mockReturnValue(motion as MediaQueryList);
    const changeTo = async (isReduced: boolean): Promise<void> => {
      motion.matches = isReduced;
      motion.dispatchEvent(new Event('change'));
      await nextTick();
    };
    await open();
    expect(asked).toHaveBeenCalledWith('(prefers-reduced-motion: reduce)');
    expect(wrapper.text()).not.toContain(help);
    await changeTo(true);
    expect(wrapper.text()).toContain(help);
    await changeTo(false);
    expect(wrapper.text()).not.toContain(help);

    motion.matches = true;
    wrapper.unmount();
    await open();
    expect(wrapper.text()).toContain(help);
    expect(toggle('Show shutter animation').element.disabled).toBe(false);
  });

  it('reverts launch at login and explains a failure inline', async () => {
    await open();
    responses.settings_update = reject(launchFailed);
    await toggle('Launch at login').setValue(false);
    await flushPromises();
    expect(toggle('Launch at login').element.checked).toBe(true);
    expect(alerts()).toEqual([LAUNCH_ERROR]);
  });

  it('shows a launch-at-login failure from app start', async () => {
    await open(settingsView({ launchError: launchFailed }));
    expect(alerts()).toEqual([LAUNCH_ERROR]);
  });

  it('keeps a later change when an earlier one fails', async () => {
    await open();
    let failFirst: (error: unknown) => void = () => undefined;
    const first = new Promise((_resolve, fail) => (failFirst = fail));
    const second = settingsView({
      general: {
        afterCapture: {
          copyToClipboard: true,
          showQuickCard: false,
          playSound: false,
          shutterEffect: true,
        },
      },
    });
    const answers = [first, second];
    responses.settings_update = () => answers.shift();
    await toggle('Play shutter sound').setValue(true);
    await toggle('Show preview card').setValue(false);
    failFirst({ code: 'internal', messageKey: 'error.internal', params: {} });
    await flushPromises();
    expect(toggle('Play shutter sound').element.checked).toBe(false);
    expect(toggle('Show preview card').element.checked).toBe(false);
    expect(callsTo('settings_update')).toHaveLength(2);
  });

  it('reverts a failed change even when the permission was refreshed meanwhile', async () => {
    await open();
    let fail: (error: unknown) => void = () => undefined;
    responses.settings_update = () => new Promise((_resolve, reject) => (fail = reject));
    responses.permission_status = () => ({
      screenRecording: 'notGranted',
      requestedThisSession: false,
    });
    await toggle('Launch at login').setValue(false);
    window.dispatchEvent(new Event('focus'));
    await flushPromises();
    fail(launchFailed);
    await flushPromises();
    expect(toggle('Launch at login').element.checked).toBe(true);
    expect(wrapper.get('[data-test="permission"]').text()).toContain('Not granted');
  });

  it('reverts another control and shows the error when persisting fails', async () => {
    await open();
    responses.settings_update = reject({
      code: 'internal',
      messageKey: 'error.internal',
      params: {},
    });
    await select('File format').setValue('jpg');
    await flushPromises();
    expect(select('File format').element.value).toBe('png');
    expect(alerts()).toEqual(['Something went wrong.']);
  });
});

describe('settings save folder', () => {
  it('shows the folder chosen in the dialog', async () => {
    await open();
    responses.pick_save_folder = () => settingsView({ saveFolderName: 'Captures' });
    await button('Change…').trigger('click');
    await flushPromises();
    expect(callsTo('pick_save_folder')).toHaveLength(1);
    expect(wrapper.get('[data-test="folder"]').text()).toBe('~/Pictures/Captures');
  });

  it.each<[CommandErrorView['code'], string, string[]]>([
    ['dialog-cancelled', 'error.dialog-cancelled', []],
    [
      'save-folder-invalid',
      'settings.general.folderInvalid',
      ["This folder can't be written to. Choose another one."],
    ],
  ])('keeps the folder after %s', async (code, messageKey, shown) => {
    await open();
    responses.pick_save_folder = reject({ code, messageKey, params: {} });
    await button('Change…').trigger('click');
    await flushPromises();
    expect(wrapper.get('[data-test="folder"]').text()).toBe('~/Pictures/Glintshot');
    expect(alerts()).toEqual(shown);
  });

  it('opens one folder dialog at a time', async () => {
    await open();
    responses.pick_save_folder = () => new Promise(() => undefined);
    await button('Change…').trigger('click');
    await button('Change…').trigger('click');
    expect(callsTo('pick_save_folder')).toHaveLength(1);
  });
});

describe('settings screen recording', () => {
  const denied = { screenRecording: 'notGranted', requestedThisSession: false } as const;
  const granted = { screenRecording: 'granted', requestedThisSession: false } as const;

  it('offers System Settings only while the permission is missing', async () => {
    await open(settingsView({ permission: denied }));
    expect(wrapper.get('[data-test="permission"]').text()).toContain('Not granted');
    await button('Open System Settings').trigger('click');
    expect(callsTo('open_screen_recording_settings')).toHaveLength(1);

    responses.permission_status = () => granted;
    window.dispatchEvent(new Event('focus'));
    await flushPromises();
    expect(wrapper.get('[data-test="permission"]').text()).toBe('Granted');
  });

  it('says that no permission is required where the system has none', async () => {
    const permission = { screenRecording: 'notRequired', requestedThisSession: false } as const;
    await open(settingsView({ permission }));
    expect(wrapper.get('[data-test="permission"]').text()).toBe('Not required');
    expect(wrapper.find('[data-test="permission"] button').exists()).toBe(false);
  });

  it('shows why System Settings did not open', async () => {
    await open(settingsView({ permission: denied }));
    responses.open_screen_recording_settings = reject({
      code: 'unsupported',
      messageKey: 'error.unsupported',
      params: {},
    });
    await button('Open System Settings').trigger('click');
    await flushPromises();
    expect(alerts()).toEqual(["This isn't supported on this system."]);
  });

  it('follows permission:changed', async () => {
    await open(settingsView({ permission: denied }));
    events.broadcast('permission:changed', granted);
    await flushPromises();
    expect(wrapper.get('[data-test="permission"]').text()).toBe('Granted');
  });
});

describe('settings window', () => {
  it('follows settings changed elsewhere', async () => {
    await open();
    events.broadcast('settings:changed', settingsView({ saveFolderName: 'Elsewhere' }));
    await flushPromises();
    expect(wrapper.get('[data-test="folder"]').text()).toBe('~/Pictures/Elsewhere');
  });

  it('explains when the settings cannot be loaded', async () => {
    responses.settings_get = reject({
      code: 'internal',
      messageKey: 'error.internal',
      params: {},
    });
    wrapper = mount(SettingsApp, {
      global: { plugins: [createPinia(), createAppI18n('en'), providePlatform('macos')] },
      attachTo: document.body,
    });
    await flushPromises();
    expect(alerts()).toEqual(['Something went wrong.']);
    expect(callsTo('report_frontend_error')).toEqual([{ code: 'internal', where: 'settings' }]);
  });

  const sections = () =>
    wrapper
      .findAll('nav button')
      .map((item) => [item.text(), item.attributes('aria-current') ?? null]);

  it('has five sections and marks the one that is shown', async () => {
    await open();
    expect(sections()).toEqual([
      ['General', 'page'],
      ['Shortcuts', null],
      ['Editor', null],
      ['Clipboard', null],
      ['About', null],
    ]);
    expect(wrapper.findAll('nav a')).toHaveLength(0);
    await button('Editor').trigger('click');
    expect(sections()).toEqual([
      ['General', null],
      ['Shortcuts', null],
      ['Editor', 'page'],
      ['Clipboard', null],
      ['About', null],
    ]);
    expect(wrapper.findAll('h2').map((heading) => heading.text())).toEqual([
      'Default drawing style',
      'Redaction',
      'Behavior',
    ]);
    await button('General').trigger('click');
    expect(wrapper.findAll('h2')[0]?.text()).toBe('After capture');
  });

  it.each([
    ['#shortcuts', 'Shortcuts'],
    ['#editor', 'Editor'],
    ['#clipboard', 'Clipboard'],
    ['#about', 'About'],
    ['', 'General'],
    ['#history', 'General'],
  ])('opens on the section of its address: "%s"', async (hash, name) => {
    window.location.hash = hash;
    await open();
    window.location.hash = '';
    expect(sections().find(([, current]) => current === 'page')?.[0]).toBe(name);
  });

  it('shows the section the tray asks for', async () => {
    await open();
    events.emitTo('settings', 'settings:show-tab', { tab: 'shortcuts' });
    await flushPromises();
    expect(sections()[1]).toEqual(['Shortcuts', 'page']);
    expect(wrapper.findAll('h2')[0]?.text()).toBe('Global shortcuts');
  });

  it('leaves the error of one section behind', async () => {
    await open();
    responses.settings_update = reject({
      code: 'internal',
      messageKey: 'error.internal',
      params: {},
    });
    await pattern().setValue('');
    await select('File format').setValue('jpg');
    await flushPromises();
    responses.settings_update = reject({
      code: 'settings-invalid',
      messageKey: 'error.settings-invalid',
      params: {},
    });
    await pattern().setValue('/');
    await flushPromises();
    expect(alerts()).toHaveLength(2);
    events.emitTo('settings', 'settings:show-tab', { tab: 'general' });
    await flushPromises();
    expect(alerts()).toHaveLength(2);
    await button('Editor').trigger('click');
    expect(alerts()).toEqual([]);
    await button('General').trigger('click');
    expect(alerts()).toEqual([]);
  });
});
