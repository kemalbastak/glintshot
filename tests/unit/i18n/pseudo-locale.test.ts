import { clearMocks, mockConvertFileSrc, mockIPC } from '@tauri-apps/api/mocks';
import { createPinia } from 'pinia';
import { page } from 'vitest/browser';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';
import '../../../src/styles/base.css';
import { createAppI18n, type AppI18n, type MessageSchema } from '../../../src/i18n';
import type { SettingsPatchView, ShelfView, UpdaterView } from '../../../src/ipc/types';
import en from '../../../src/locales/en.json';
import { useSettingsStore } from '../../../src/stores/settings';
import EditorApp from '../../../src/windows/editor/EditorApp.vue';
import EditorToolbar from '../../../src/windows/editor/components/EditorToolbar.vue';
import HintPill from '../../../src/windows/overlay/components/HintPill.vue';
import InlineToolbar from '../../../src/windows/overlay/components/InlineToolbar.vue';
import ReadingPill from '../../../src/windows/overlay/components/ReadingPill.vue';
import TextToolbar from '../../../src/windows/overlay/components/TextToolbar.vue';
import { idleView } from '../../../src/windows/overlay/session';
import PinApp from '../../../src/windows/pin/PinApp.vue';
import { providePlatform } from '../../../src/windows/platform';
import AboutTab from '../../../src/windows/settings/components/AboutTab.vue';
import ClipboardTab from '../../../src/windows/settings/components/ClipboardTab.vue';
import EditorTab from '../../../src/windows/settings/components/EditorTab.vue';
import GeneralTab from '../../../src/windows/settings/components/GeneralTab.vue';
import SettingsNav from '../../../src/windows/settings/components/SettingsNav.vue';
import ShortcutsTab from '../../../src/windows/settings/components/ShortcutsTab.vue';
import ShelfApp from '../../../src/windows/shelf/ShelfApp.vue';
import { mountInBrowser } from '../../setup/browser-mount';
import { editorView, makeEditor, onImage, serveShot } from '../../setup/editor';
import { clipboardOverview, settingsView } from '../../setup/settings';
import { imageItem, maskedItem, shelfItem, shelfPage, shelfView } from '../../setup/shelf-window';
import { routeTauriEvents } from '../../setup/tauri-events';
import { appInfo, updaterView } from '../../setup/updater';

const SETTINGS_WINDOW = { width: 720, height: 560 };
const EDITOR_WINDOW = { width: 760, height: 480 };
const SMALL_DISPLAY = { width: 1024, height: 640 };
const SHELF_WINDOWS = {
  bottom: { width: 1232, height: 300 },
  left: { width: 300, height: 620 },
};
const PIN_WINDOW = { width: 240, height: 120 };
const SETTINGS_NAV_WIDTH = 200;
const CONTENT_PADDING = '24px 32px';

function pseudo(message: string): string {
  return message.replace(/\{'[^']*'\}|\{[^}]*\}|[^\s{}|@]+/g, (part) =>
    part.startsWith('{') ? part : part + 'é'.repeat(Math.ceil(part.length * 0.4)),
  );
}

function pseudoI18n(): AppI18n {
  const i18n = createAppI18n('en');
  const longer = Object.fromEntries(
    Object.entries(en).map(([key, message]) => [key, pseudo(message)]),
  ) as MessageSchema;
  i18n.global.setLocaleMessage('en', longer);
  return i18n;
}

function clipped(root: Element): string[] {
  return [root, ...root.querySelectorAll('*')]
    .filter((node): node is HTMLElement => node instanceof HTMLElement)
    .filter((node) => getComputedStyle(node).display !== 'inline')
    .filter((node) => node.scrollWidth > node.clientWidth)
    .map((node) => `${node.tagName}.${node.className} ${node.scrollWidth} > ${node.clientWidth}`);
}

beforeAll(async () => {
  await page.viewport(SETTINGS_WINDOW.width, SETTINGS_WINDOW.height);
  await document.fonts.ready;
});

describe('pseudo-locale-40pct-no-clip', () => {
  it('makes a message 40 % longer and keeps its placeholders', () => {
    const { t } = pseudoI18n().global;
    const source = en['settings.general.copyToClipboard'];
    expect(t('settings.general.copyToClipboard').length).toBeGreaterThanOrEqual(
      source.length * 1.4 - source.split(' ').length,
    );
    expect(t('settings.general.languageSystem', { name: 'Türkçe' })).toContain('Türkçe');
  });

  it.each([
    ['granted', settingsView()],
    [
      'permission missing and launch error',
      settingsView({
        permission: { screenRecording: 'notGranted', requestedThisSession: false },
        launchError: {
          code: 'autostart-failed',
          messageKey: 'settings.general.launchError',
          params: {},
        },
        systemLanguageName: 'Türkçe',
        saveFolderName: 'Screenshots',
      }),
    ],
  ])('settings general tab, %s', (_name, view) => {
    const content = document.createElement('div');
    content.style.width = `${SETTINGS_WINDOW.width - SETTINGS_NAV_WIDTH}px`;
    content.style.padding = CONTENT_PADDING;
    document.body.append(content);
    const plugins = [createPinia(), pseudoI18n(), providePlatform('windows')];
    mountInBrowser(GeneralTab, { view }, plugins, content);
    expect(content.textContent).toContain('Launchéé');
    expect(content.querySelectorAll('[data-test="row"]')).toHaveLength(9);
    expect(clipped(content)).toEqual([]);
  });

  function settingsContent(): HTMLElement {
    const content = document.createElement('div');
    content.style.width = `${SETTINGS_WINDOW.width - SETTINGS_NAV_WIDTH}px`;
    content.style.padding = CONTENT_PADDING;
    document.body.append(content);
    return content;
  }

  it('settings navigation', () => {
    const host = mountInBrowser(SettingsNav, { tab: 'shortcuts' }, [pseudoI18n()]);
    expect(host.textContent).toContain('Shortcutséé');
    expect(clipped(host)).toEqual([]);
  });

  it('settings shortcuts tab with a system shortcut and an offer to undo', async () => {
    const content = settingsContent();
    routeTauriEvents('settings', (name, args) => {
      if (name !== 'settings_update') return null;
      const { patch } = args as { patch: SettingsPatchView };
      if (patch.op === 'resetShortcuts') return settingsView();
      throw {
        code: 'shortcut-reserved',
        messageKey: 'shortcuts.warning.reserved',
        params: {},
      };
    });
    const pinia = createPinia();
    const view = settingsView();
    const plugins = [pinia, pseudoI18n(), providePlatform('windows')];
    mountInBrowser(ShortcutsTab, { view }, plugins, content);
    useSettingsStore(pinia).view = view;
    expect(content.textContent).toContain('Assignéé');
    expect(content.querySelectorAll('[data-test="row"]')).toHaveLength(20);
    expect(clipped(content)).toEqual([]);

    const cap = content.querySelector('.cap') as HTMLElement;
    cap.click();
    await expect.poll(() => cap.textContent).toContain('Pressé');
    expect(clipped(content)).toEqual([]);
    const init = { key: '4', code: 'Digit4', metaKey: true, ctrlKey: true, shiftKey: true };
    window.dispatchEvent(new KeyboardEvent('keydown', { ...init, altKey: true }));
    await expect.poll(() => content.textContent).toContain('Conflictséé');
    expect(clipped(content)).toEqual([]);

    const reset = [...content.querySelectorAll('button')].at(-1);
    reset?.click();
    await expect.poll(() => content.textContent).toContain('Undoé');
    expect(clipped(content)).toEqual([]);
    clearMocks();
  });

  it('settings editor tab', () => {
    const content = settingsContent();
    const plugins = [createPinia(), pseudoI18n()];
    mountInBrowser(EditorTab, { view: settingsView() }, plugins, content);
    expect(content.textContent).toContain('Double-headedéé');
    expect(content.textContent).toContain('secret.éé');
    expect(content.querySelectorAll('[data-test="row"]')).toHaveLength(9);
    expect(clipped(content)).toEqual([]);
    for (const label of content.querySelectorAll('.row__label')) {
      expect(label.getBoundingClientRect().width).toBeGreaterThan(50);
    }
  });

  it('settings clipboard tab with every notice and its dialogs', async () => {
    const content = settingsContent();
    const answers: Record<string, () => unknown> = {
      clipboard_overview: () => clipboardOverview({ oldCopy: true, readDenied: true }),
      running_apps: () => [{ id: 'app.notes', name: 'Notes' }],
    };
    routeTauriEvents('settings', (name) => answers[name]?.() ?? null);
    const view = settingsView({
      clipboard: {
        enabled: false,
        types: { text: false, image: false, link: false, file: false, color: false },
        excludedApps: [{ id: 'app.notes', name: 'Notes' }],
      },
    });
    const plugins = [createPinia(), pseudoI18n(), providePlatform('windows')];
    mountInBrowser(ClipboardTab, { view }, plugins, content);
    await expect.poll(() => content.textContent).toContain('blockingéé');
    expect(content.textContent).toContain('saved.éé');
    expect(content.textContent).toContain('nothingéé');
    expect(content.querySelectorAll('[data-test="row"]')).toHaveLength(7);
    expect(clipped(content)).toEqual([]);
    for (const label of content.querySelectorAll('.row__label')) {
      expect(label.getBoundingClientRect().width).toBeGreaterThan(50);
    }

    const buttons = () => [...content.querySelectorAll('button')];
    const press = (text: string): void =>
      buttons()
        .find((button) => button.textContent?.trim().startsWith(text))
        ?.click();
    const dialog = () => content.querySelector('dialog') as HTMLElement;
    const keep = content.querySelector('select') as HTMLSelectElement;
    keep.value = '7';
    keep.dispatchEvent(new Event('change'));
    for (const [opener, text] of [
      ['', 'olderéé'],
      ['Addéé', 'Addedéé'],
      ['Clearéé', 'pinnedéé'],
    ] as const) {
      if (opener) press(opener);
      await expect.poll(() => dialog()?.textContent).toContain(text);
      expect(clipped(dialog())).toEqual([]);
      const cancel = [...dialog().querySelectorAll('button')].find((button) =>
        button.textContent?.trim().startsWith('Cancel'),
      );
      cancel?.click();
      await expect.poll(dialog).toBeNull();
    }
    clearMocks();
  });

  const version = '10.20.30';
  it.each<[string, Partial<UpdaterView>, string]>([
    ['unconfigured', { state: 'unconfigured' }, 'build.éé'],
    ['idle', { state: 'idle', lastCheck: 1_800_000_000_000 }, 'checkéé'],
    ['checking', { state: 'checking' }, 'Checkingéé'],
    [
      'available',
      { state: 'available', version, notes: `${'x'.repeat(200)}\nFaster` },
      'Downloadéé',
    ],
    ['downloading', { state: 'downloading', version, percent: 42 }, '42%'],
    ['ready', { state: 'ready', version, installsOnQuit: true, problem: 'signature' }, 'Restartéé'],
    ['installing', { state: 'ready', version, activity: 'installing' }, 'Installingéé'],
    ['manual-only', { state: 'manual-only', version }, 'releaseéé'],
    ['check-failed', { state: 'check-failed', problem: 'offline' }, 'connectionéé'],
    ['signature-invalid', { state: 'signature-invalid', problem: 'signature' }, 'securityéé'],
    ['install-failed', { state: 'install-failed', version }, 'installedéé'],
  ])('settings about tab, %s', async (_name, over, text) => {
    const content = settingsContent();
    const answers: Record<string, unknown> = {
      app_info: appInfo({ links: true, license: 'Apache-2.0' }),
      updater_state: updaterView(over),
    };
    routeTauriEvents('settings', (name) => answers[name] ?? null);
    const plugins = [createPinia(), pseudoI18n(), providePlatform('windows')];
    mountInBrowser(AboutTab, { view: settingsView() }, plugins, content);
    await expect.poll(() => content.textContent).toContain(text);
    await expect.poll(() => content.textContent).toContain('translateéé');
    expect(clipped(content)).toEqual([]);
    for (const button of content.querySelectorAll('button')) {
      expect(button.getBoundingClientRect().height).toBeGreaterThanOrEqual(36);
    }
    clearMocks();
  });

  it('settings licence list with an open text', async () => {
    const content = settingsContent();
    routeTauriEvents('settings', (name) => (name === 'app_info' ? appInfo() : updaterView()));
    const plugins = [createPinia(), pseudoI18n(), providePlatform('windows')];
    mountInBrowser(AboutTab, { view: settingsView() }, plugins, content);
    const buttons = () => [...content.querySelectorAll('button')];
    buttons().at(-1)?.click();
    await expect.poll(() => content.querySelectorAll('[data-test="component"]').length).toBe(50);
    content.querySelector<HTMLElement>('[data-test="component"] button')?.click();
    await expect.poll(() => content.textContent).toContain('Permission is hereby granted');
    expect(clipped(content)).toEqual([]);
    for (const button of buttons()) {
      expect(button.getBoundingClientRect().height).toBeGreaterThanOrEqual(36);
    }
    buttons()[0]?.focus();
    expect(getComputedStyle(buttons()[0] as Element).outlineStyle).toBe('solid');
    clearMocks();
  });

  it.each([
    ['area', { phase: 'selecting', mode: 'area', intent: 'capture' }, 'Spaceéé'],
    ['window', { phase: 'selecting', mode: 'window', intent: 'capture' }, 'Spaceéé'],
    ['text', { phase: 'selected', mode: 'area', intent: 'text' }, 'copyéé'],
  ])('overlay hint pill in %s mode', (_name, state, text) => {
    const host = mountInBrowser(HintPill, { platform: 'macos', ...state }, [pseudoI18n()]);
    const pill = host.firstElementChild as Element;
    expect(pill.textContent).toContain(text);
    expect(clipped(pill)).toEqual([]);
    const { left, right } = pill.getBoundingClientRect();
    expect(left).toBeGreaterThanOrEqual(0);
    expect(right).toBeLessThanOrEqual(SETTINGS_WINDOW.width);
  });

  it('overlay toolbar', () => {
    const host = mountInBrowser(
      InlineToolbar,
      {
        selection: { x: 10, y: 100, width: 600, height: 200 },
        monitor: { x: 0, y: 0, ...SETTINGS_WINDOW },
        snapshot: idleView.snapshot,
      },
      [pseudoI18n()],
    );
    expect(host.textContent).toContain('Doneéé');
    expect(clipped(host.firstElementChild as Element)).toEqual([]);
  });

  it.each([
    ['overlay', InlineToolbar, SMALL_DISPLAY.width],
    ['editor', EditorToolbar, 1012],
    ['wider editor', EditorToolbar, 1060],
  ])('%s toolbar with the arrow styles', async (_name, toolbar, width) => {
    await page.viewport(width, SMALL_DISPLAY.height);
    const monitor = { x: 0, y: 0, width, height: SMALL_DISPLAY.height };
    const selection = { x: width - 80, y: 100, width: 60, height: 200 };
    const snapshot = { ...idleView.snapshot, selectedArrow: 'curved' as const };
    const props = { selection, monitor, windowBox: monitor, snapshot };
    const host = mountInBrowser(toolbar, props, [pseudoI18n()]);
    const bar = host.firstElementChild as Element;
    await expect.poll(() => bar.getBoundingClientRect().right).toBeLessThan(width + 1);
    expect(bar.getBoundingClientRect().left).toBeGreaterThanOrEqual(0);
    expect(clipped(bar)).toEqual([]);
    const styles = host.querySelectorAll('[aria-label^="Arrowéé"] button');
    expect(styles).toHaveLength(3);
    for (const button of styles) {
      const { width: wide, height } = button.getBoundingClientRect();
      expect(Math.min(wide, height)).toBeGreaterThanOrEqual(36);
    }
    await page.viewport(SETTINGS_WINDOW.width, SETTINGS_WINDOW.height);
  });

  it.each([
    ['text toolbar', TextToolbar, 'Copyéé'],
    ['reading pill', ReadingPill, 'Readingéé'],
  ])('overlay %s', (_name, component, text) => {
    const selection = { x: 700, y: 500, width: 20, height: 60 };
    const monitor = { x: 0, y: 0, ...SETTINGS_WINDOW };
    const host = mountInBrowser(component, { selection, monitor }, [pseudoI18n()]);
    const panel = host.firstElementChild as Element;
    expect(panel.textContent).toContain(text);
    expect(clipped(panel)).toEqual([]);
    for (const button of panel.querySelectorAll('button')) {
      const { width, height } = button.getBoundingClientRect();
      expect(Math.min(width, height)).toBeGreaterThanOrEqual(36);
    }
  });

  const shelfItemsOfEveryKind = [
    shelfItem({ pinned: true }),
    shelfItem({ id: 2, kind: 'code', truncated: true }),
    shelfItem({ id: 3, kind: 'link', preview: 'https://example.com/a/very/long/way' }),
    shelfItem({ id: 4, kind: 'color', preview: 'rgb(242, 181, 68)' }),
    shelfItem({ id: 5, kind: 'file', preview: 'a design with a long name.pdf', fileCount: 3 }),
    maskedItem({ id: 6, sensitive: 'secret' }),
    imageItem({ id: 7, kind: 'screenshot', reduced: true }),
  ];

  it.each<[string, 'bottom' | 'left', Partial<ShelfView>, string]>([
    ['cards', 'bottom', { page: shelfPage(shelfItemsOfEveryKind) }, 'Screenshoté'],
    ['rows', 'left', { page: shelfPage(shelfItemsOfEveryKind) }, 'hiddené'],
    ['switched off', 'bottom', { page: shelfPage([]), savingAny: false }, 'settingséé'],
    ['switched off at a side', 'left', { page: shelfPage([]), savingAny: false }, 'settingséé'],
    ['failed at a side', 'left', { page: null }, 'loadéé'],
  ])('shelf with %s', async (_name, position, over, text) => {
    const { width, height } = SHELF_WINDOWS[position];
    await page.viewport(width, height);
    const answers: Record<string, unknown> = {
      shelf_ready: shelfView({ position, ...over }),
      shelf_file_status: [],
    };
    routeTauriEvents('shelf', (name) => answers[name] ?? null);
    mockConvertFileSrc('macos');
    const host = mountInBrowser(ShelfApp, {}, [pseudoI18n(), providePlatform('windows')]);
    await expect.poll(() => host.textContent).toContain(text);
    expect(host.innerHTML).not.toMatch(/shelf\.[a-z]/);
    const cut = [...host.querySelectorAll('button, .notice, [role="option"], .card__time')]
      .filter((node) => node.scrollWidth > node.clientWidth)
      .map((node) => `${node.id}${node.className}`);
    expect(cut).toEqual([]);
    for (const time of host.querySelectorAll('.card__time')) {
      const card = time.closest('[role="option"]')?.getBoundingClientRect();
      expect(time.getBoundingClientRect().right).toBeLessThan(card?.right ?? 0);
    }
    await page.viewport(SETTINGS_WINDOW.width, SETTINGS_WINDOW.height);
    clearMocks();
  });

  it('pin that cannot show its image', async () => {
    mockIPC((name) => {
      if (name === 'pin_open')
        throw { code: 'not-found', messageKey: 'error.not-found', params: {} };
      return null;
    });
    await page.viewport(PIN_WINDOW.width, PIN_WINDOW.height);
    const host = mountInBrowser(PinApp, {}, [pseudoI18n()]);
    await expect.poll(() => host.textContent).toContain('longeréé');
    const failure = host.querySelector('[role="alert"]') as HTMLElement;
    expect(clipped(failure)).toEqual([]);
    expect(failure.scrollHeight).toBeLessThanOrEqual(PIN_WINDOW.height);
    clearMocks();
  });

  it.each(['macos', 'windows'] as const)(
    'editor in its smallest window on %s',
    async (platform) => {
      await page.viewport(EDITOR_WINDOW.width, EDITOR_WINDOW.height);
      const size = { width: 16_384, height: 16 };
      serveShot(new Uint8Array(size.width * size.height * 4));
      const { session } = makeEditor(editorView({ platform, ...size }));
      const host = mountInBrowser(EditorApp, { session }, [pseudoI18n()]);
      await session.start();
      session.selectTool('crop');
      const { width, height } = host.querySelector('[role="region"]')?.getBoundingClientRect() ?? {
        width: 0,
        height: 0,
      };
      const middle = { ...onImage(0, 0), x: width / 2, y: height / 2 };
      session.pointerDown(middle);
      session.pointerMove({ ...middle, x: middle.x + 0.2 });
      await session.insertFile(new File(['text'], 'notes.txt'));
      await nextTick();
      expect(host.textContent).toContain('Saveéé');
      expect(host.textContent).toContain('cropéé');
      expect(host.textContent).toContain('megapixels.éé');
      const scrollsByDesign = host.querySelector('.toolbar__row');
      const cut = [...host.querySelectorAll('.bottom-bar, .crop-bar, .inline-toast')].flatMap(
        clipped,
      );
      expect(cut).toEqual([]);
      expect(scrollsByDesign?.getBoundingClientRect().right).toBe(EDITOR_WINDOW.width);
      for (const button of host.querySelectorAll('.bottom-bar button, .crop-bar button')) {
        const { left, right } = button.getBoundingClientRect();
        expect(left).toBeGreaterThanOrEqual(0);
        expect(right).toBeLessThanOrEqual(EDITOR_WINDOW.width);
      }
      vi.unstubAllGlobals();
      clearMocks();
    },
  );
});
