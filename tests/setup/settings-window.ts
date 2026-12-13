import { clearMocks } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { createPinia } from 'pinia';
import { vi } from 'vitest';
import { createAppI18n, type AppLocale } from '../../src/i18n';
import type {
  CommandErrorView,
  Platform,
  SettingsPatchView,
  SettingsView,
} from '../../src/ipc/types';
import { providePlatform } from '../../src/windows/platform';
import SettingsApp from '../../src/windows/settings/SettingsApp.vue';
import { settingsView } from './settings';
import { routeTauriEvents } from './tauri-events';

type Answer = (args: Record<string, unknown>) => unknown;

export function settingsWindow() {
  const command = vi.fn<(name: string, args: Record<string, unknown>) => unknown>();
  const responses: Record<string, Answer> = { settings_update: () => settingsView() };
  command.mockImplementation((name, args) => responses[name]?.(args) ?? null);
  const events = routeTauriEvents('settings', command);
  let wrapper: VueWrapper | null = null;

  async function open(
    hash: string,
    view: SettingsView = settingsView(),
    { platform = 'macos', locale = 'en' }: { platform?: Platform; locale?: AppLocale } = {},
  ): Promise<VueWrapper> {
    window.location.hash = hash;
    responses.settings_get = () => view;
    wrapper = mount(SettingsApp, {
      global: { plugins: [createPinia(), createAppI18n(locale), providePlatform(platform)] },
      attachTo: document.body,
    });
    await flushPromises();
    return wrapper;
  }

  const shown = (): VueWrapper => {
    if (!wrapper) throw new Error('the settings window is not open');
    return wrapper;
  };

  function button(name: string) {
    const found = shown()
      .findAll('button')
      .find((b) => b.text() === name || b.attributes('aria-label') === name);
    if (!found) throw new Error(`no button named ${name}`);
    return found;
  }

  const callsTo = (name: string) =>
    command.mock.calls.filter(([called]) => called === name).map(([, args]) => args);

  return {
    events,
    responses,
    open,
    button,
    callsTo,
    patches: () => callsTo('settings_update').map(({ patch }) => patch as SettingsPatchView),
    recordingCalls: () => callsTo('shortcut_recording').map(({ active }) => active),
    has: (name: string) =>
      shown()
        .findAll('button')
        .some((b) => b.text() === name || b.attributes('aria-label') === name),
    alerts: () =>
      shown()
        .findAll('[role="alert"]')
        .map((alert) => alert.text()),
    reject(error: Partial<CommandErrorView> & Pick<CommandErrorView, 'code'>): void {
      const { code, messageKey = `error.${code}`, params = {} } = error;
      responses.settings_update = () => {
        throw { code, messageKey, params };
      };
    },
    close(): void {
      wrapper?.unmount();
      wrapper = null;
      window.location.hash = '';
      clearMocks();
    },
  };
}
