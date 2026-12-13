import { clearMocks, mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { afterEach, expect, it, vi } from 'vitest';
import { settingsView } from '../../setup/settings';
import { routeTauriEvents } from '../../setup/tauri-events';

const LABEL = 'pin-2';
const appInfo = {
  version: '0.2.0',
  platform: 'macos',
  locale: 'en',
  windowLabel: LABEL,
  license: null,
  links: false,
};
const view = {
  shotId: 7,
  logicalWidth: 400,
  logicalHeight: 200,
  scale: 1,
  minScale: 0.1,
  maxScale: 8,
  title: 'Pinned screenshot',
};

afterEach(() => {
  document.body.replaceChildren();
  clearMocks();
});

it('guards the pin page, opens it once and follows a language change', async () => {
  document.body.innerHTML = '<div id="app"></div>';
  const command = vi.fn((name: string) => {
    if (name === 'app_info') return appInfo;
    return name === 'pin_open' ? view : null;
  });
  const route = routeTauriEvents(LABEL, command);
  mockConvertFileSrc('macos');
  await import('../../../src/windows/pin/main');

  const drop = new Event('drop', { cancelable: true });
  window.dispatchEvent(drop);
  expect(drop.defaultPrevented).toBe(true);

  const name = () => document.querySelector('img')?.getAttribute('alt');
  await vi.waitFor(() => expect(name()).toBe('Pinned screenshot'));
  await vi.waitFor(() => expect(route.listening('settings:changed')).toBe(true));
  expect(command.mock.calls.filter(([called]) => called === 'pin_open')).toHaveLength(1);

  route.broadcast('settings:changed', settingsView({ resolvedLocale: 'tr' }));
  await vi.waitFor(() => expect(name()).toBe('Sabitlenmiş ekran görüntüsü'));
});
