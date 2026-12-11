import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n } from '../../../src/i18n';
import { installLocaleSync } from '../../../src/i18n/locale-sync';

const settingsChanged = (resolvedLocale: 'en' | 'tr') => ({
  settings: {
    version: 1,
    general: {
      language: resolvedLocale,
      launchAtLogin: true,
      afterCapture: { copyToClipboard: true, showQuickCard: true, playSound: false },
      save: { folder: '/tmp/Glintshot', format: 'png', filenamePattern: 'Glintshot {date}' },
    },
    shortcuts: {
      captureArea: { mac: 'Cmd+Shift+D', win: null },
      captureWindow: { mac: null, win: null },
      captureFull: { mac: null, win: null },
      recaptureLast: { mac: null, win: null },
      captureText: { mac: null, win: null },
      clipboardHistory: { mac: null, win: null },
      openRecent: { mac: null, win: null },
      pasteNextQueued: { mac: null, win: null },
      tools: {
        arrow: 'A',
        rect: 'R',
        ellipse: 'E',
        line: 'L',
        pen: 'P',
        text: 'T',
        mosaic: 'M',
        highlight: 'H',
        step: 'N',
        crop: 'C',
        select: 'V',
        image: 'I',
      },
    },
    editor: {
      defaultColor: '#F2B544',
      strokeWidth: 'medium',
      fontSizePt: 18,
      arrowStyle: 'curved',
      mosaic: { mode: 'pixelate', intensity: 6 },
      rememberLastTool: true,
      closeAfterSave: true,
      saveRetina2x: true,
    },
    clipboard: {
      enabled: true,
      retentionDays: 30,
      shelf: { position: 'bottom', horizontalHeight: 300, verticalWidth: 380 },
      types: { text: true, image: true, link: true, file: true, color: true },
      ocrImages: true,
      maskSensitive: true,
      skipPasswordManagers: true,
      excludedApps: [],
    },
    updates: { autoDownload: true },
  },
  resolvedLocale,
  systemLanguageName: 'English',
  saveFolderName: 'Glintshot',
  permission: { screenRecording: 'granted', requestedThisSession: false },
  launchError: null,
});

beforeEach(() => {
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
    await emit('settings:changed', settingsChanged('tr'));
    expect(i18n.global.locale.value).toBe('tr');
    expect(document.documentElement.lang).toBe('tr');
    expect(i18n.global.t('action.done')).toBe('Tamam');
  });

  it('stops syncing after the returned unlisten', async () => {
    const i18n = createAppI18n('en');
    const stop = await installLocaleSync(i18n);
    stop();
    await emit('settings:changed', settingsChanged('tr'));
    expect(i18n.global.locale.value).toBe('en');
    expect(document.documentElement.lang).toBe('en');
  });
});
