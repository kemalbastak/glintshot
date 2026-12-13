import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { createPinia, setActivePinia } from 'pinia';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { ErrorCode, SettingsPatchView, SettingsView } from '../../../src/ipc/types';
import { useSettingsStore } from '../../../src/stores/settings';
import { settingsView } from '../../setup/settings';

interface Waiting {
  patch: SettingsPatchView;
  answer: (view: SettingsView) => void;
  refuse: (code: ErrorCode) => void;
}

let waiting: Waiting[];
let reported: unknown[];
let store: ReturnType<typeof useSettingsStore>;

const flush = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0));

const recordShortcut: SettingsPatchView = {
  op: 'setShortcut',
  value: { id: 'captureArea', accelerator: 'Cmd+X', acceptReserved: false },
};

beforeEach(() => {
  waiting = [];
  reported = [];
  mockIPC((name, args) => {
    if (name === 'report_frontend_error') reported.push(args);
    if (name !== 'settings_update') return null;
    return new Promise((answer, reject) => {
      const { patch } = args as { patch: SettingsPatchView };
      const refuse = (code: ErrorCode) => reject({ code, messageKey: `error.${code}`, params: {} });
      waiting.push({ patch, answer, refuse });
    });
  });
  setActivePinia(createPinia());
  store = useSettingsStore();
  store.view = settingsView();
});

afterEach(clearMocks);

describe('changing settings', () => {
  it('sends quick changes one after the other', async () => {
    const first = store.apply({ op: 'setMosaicIntensity', value: 7 });
    const second = store.apply({ op: 'setMosaicIntensity', value: 8 });
    await flush();
    expect(waiting.map(({ patch }) => patch)).toEqual([{ op: 'setMosaicIntensity', value: 7 }]);
    expect(store.view?.settings.editor.mosaic).toEqual({ mode: 'pixelate', intensity: 7 });
    waiting[0]?.answer(settingsView({ editor: { mosaic: { mode: 'pixelate', intensity: 7 } } }));
    await expect(first).resolves.toBeNull();
    await flush();
    expect(waiting).toHaveLength(2);
    expect(store.view?.settings.editor.mosaic.intensity).toBe(8);
    waiting[1]?.answer(settingsView({ editor: { mosaic: { mode: 'pixelate', intensity: 8 } } }));
    await expect(second).resolves.toBeNull();
    expect(store.view?.settings.editor.mosaic.intensity).toBe(8);
  });

  it('a refused change does not hold up the next one', async () => {
    const first = store.apply({ op: 'setStrokeWidth', value: 'thick' });
    const second = store.apply({ op: 'setFontSize', value: 32 });
    await flush();
    waiting[0]?.refuse('internal');
    await expect(first).resolves.toMatchObject({ code: 'internal' });
    await flush();
    expect(store.view?.settings.editor).toMatchObject({ strokeWidth: 'medium', fontSizePt: 32 });
    waiting[1]?.answer(settingsView({ editor: { fontSizePt: 32 } }));
    await expect(second).resolves.toBeNull();
    expect(store.error).toBeNull();
  });

  it.each<ErrorCode>([
    'shortcut-needs-modifier',
    'shortcut-duplicate',
    'shortcut-reserved',
    'shortcut-in-use',
    'tool-key-invalid',
    'tool-key-duplicate',
  ])('%s is handed to its row and shown nowhere else', async (code) => {
    const outcome = store.apply(recordShortcut);
    await flush();
    waiting[0]?.refuse(code);
    await expect(outcome).resolves.toEqual({ code, messageKey: `error.${code}`, params: {} });
    expect(store.error).toBeNull();
    expect(store.view).toEqual(settingsView());
    expect(reported).toEqual([]);
  });

  it('an unexpected failure is reported and any other change shows it', async () => {
    const shortcut = store.apply(recordShortcut);
    await flush();
    waiting[0]?.refuse('internal');
    await shortcut;
    expect(reported).toEqual([{ code: 'internal', where: 'settings' }]);
    expect(store.error).toBeNull();
    const reset = store.apply({ op: 'resetShortcuts' });
    await flush();
    waiting[1]?.refuse('internal');
    await reset;
    expect(store.error).toMatchObject({ code: 'internal' });
  });

  it('a refused editor change goes back although the permission was refreshed meanwhile', async () => {
    const outcome = store.apply({ op: 'setSaveRetina2x', value: false });
    await flush();
    expect(store.view?.settings.editor.saveRetina2x).toBe(false);
    const permission = { screenRecording: 'notGranted', requestedThisSession: true } as const;
    store.view = { ...settingsView(), ...store.view, permission };
    waiting[0]?.refuse('internal');
    await outcome;
    expect(store.view?.settings.editor.saveRetina2x).toBe(true);
    expect(store.view?.permission).toEqual(permission);
  });

  it.each([
    [
      { op: 'setAutoCheck', value: false },
      { autoCheck: false, autoDownload: true },
    ],
    [
      { op: 'setAutoDownload', value: false },
      { autoCheck: true, autoDownload: false },
    ],
  ] as const)('%o shows at once and goes back when refused', async (patch, shown) => {
    const outcome = store.apply(patch);
    await flush();
    expect(waiting.map((sent) => sent.patch)).toEqual([patch]);
    expect(store.view?.settings.updates).toEqual(shown);
    waiting[0]?.refuse('internal');
    await outcome;
    expect(store.view?.settings.updates).toEqual({ autoCheck: true, autoDownload: true });
  });

  it('a refused change keeps settings that arrived meanwhile', async () => {
    const outcome = store.apply({ op: 'setStrokeWidth', value: 'thick' });
    await flush();
    const newer = settingsView({ editor: { fontSizePt: 32 } });
    store.view = newer;
    waiting[0]?.refuse('internal');
    await outcome;
    expect(store.view).toEqual(newer);
  });
});
