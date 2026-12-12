import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC, mockWindows } from '@tauri-apps/api/mocks';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n } from '../../../src/i18n';
import { installLocaleSync } from '../../../src/i18n/locale-sync';
import { settingsView } from '../../setup/settings';

beforeEach(() => {
  mockWindows('settings');
  mockIPC(() => null, { shouldMockEvents: true });
  document.documentElement.lang = 'en';
});

afterEach(() => {
  clearMocks();
  vi.restoreAllMocks();
});

describe('installLocaleSync', () => {
  it('applies the resolved locale and html lang on settings:changed', async () => {
    const i18n = createAppI18n('en');
    await installLocaleSync(i18n);
    await emit('settings:changed', settingsView({ resolvedLocale: 'tr' }));
    expect(i18n.global.locale.value).toBe('tr');
    expect(document.documentElement.lang).toBe('tr');
    expect(i18n.global.t('action.done')).toBe('Tamam');
  });

  it('stops syncing after the returned unlisten', async () => {
    const i18n = createAppI18n('en');
    const stop = await installLocaleSync(i18n);
    stop();
    await emit('settings:changed', settingsView({ resolvedLocale: 'tr' }));
    expect(i18n.global.locale.value).toBe('en');
    expect(document.documentElement.lang).toBe('en');
  });
});
