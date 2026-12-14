import { clearMocks } from '@tauri-apps/api/mocks';
import { flushPromises } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { EventName, QuickCardView } from '../../../src/ipc/types';
import { installKonvaStub, stubCanvas } from '../../setup/konva-stub';
import { beginEvent, stubFrames } from '../../setup/overlay';
import { settingsView } from '../../setup/settings';
import { shelfPage, shelfView } from '../../setup/shelf-window';
import { routeTauriEvents } from '../../setup/tauri-events';

const card: QuickCardView = { shotId: 3, width: 10, height: 10, status: { kind: 'copied' } };

interface WindowEntry {
  label: string;
  entry: () => Promise<unknown>;
  shown?: [EventName, unknown];
  english: string;
  turkish: string;
}

const windows: WindowEntry[] = [
  {
    label: 'overlay-1',
    entry: () => import('../../../src/windows/overlay/main'),
    shown: ['capture:begin', beginEvent()],
    english: 'select area',
    turkish: 'alan seç',
  },
  {
    label: 'quick-card',
    entry: () => import('../../../src/windows/quick-card/main'),
    shown: ['quick-card:show', card],
    english: 'Copied to clipboard',
    turkish: 'Panoya kopyalandı',
  },
  {
    label: 'settings',
    entry: () => import('../../../src/windows/settings/main'),
    english: 'Launch at login',
    turkish: 'Oturum açılınca başlat',
  },
  {
    label: 'onboarding',
    entry: () => import('../../../src/windows/onboarding/main'),
    english: 'Allow screen recording',
    turkish: 'Ekran kaydına izin verin',
  },
  {
    label: 'shelf',
    entry: () => import('../../../src/windows/shelf/main'),
    english: 'Nothing copied yet',
    turkish: 'Henüz bir şey kopyalanmadı',
  },
];

afterEach(() => {
  clearMocks();
  document.body.replaceChildren();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('locale sync', () => {
  it.each(windows)(
    'switch-updates-component: $label',
    async ({ label, entry, shown, english, turkish }) => {
      const restoreKonva = installKonvaStub();
      stubFrames();
      const context = stubCanvas().getContext('2d');
      vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(context as never);
      const permission = { screenRecording: 'notGranted', requestedThisSession: false };
      const answers: Record<string, unknown> = {
        app_info: {
          version: '0.1.0',
          platform: 'macos',
          locale: 'en',
          windowLabel: label,
          license: null,
          links: false,
        },
        settings_get: settingsView(),
        permission_status: permission,
        shelf_ready: shelfView({ page: shelfPage([]) }),
      };
      const events = routeTauriEvents(label, (name) => answers[name] ?? null);
      const root = document.createElement('div');
      root.id = 'app';
      document.body.append(root);

      await entry();
      await vi.waitFor(() => expect(events.listening('settings:changed')).toBe(true));
      await flushPromises();
      if (shown) events.emitTo(label, ...shown);
      await vi.waitFor(() => expect(document.body.textContent).toContain(english));

      events.broadcast('settings:changed', settingsView({ resolvedLocale: 'tr' }));
      await flushPromises();
      expect(document.body.textContent).toContain(turkish);
      expect(document.body.textContent).not.toContain(english);
      expect(document.documentElement.lang).toBe('tr');
      restoreKonva();
    },
  );
});
