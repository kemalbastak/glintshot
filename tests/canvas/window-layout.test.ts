import { clearMocks, mockConvertFileSrc, mockIPC } from '@tauri-apps/api/mocks';
import { createPinia } from 'pinia';
import { page, userEvent } from 'vitest/browser';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import '../../src/styles/base.css';
import ColorStrokePopover from '../../src/annotation-ui/ColorStrokePopover.vue';
import { createAppI18n, type AppLocale } from '../../src/i18n';
import type { PermissionView, SettingsView, ToastView } from '../../src/ipc/types';
import OnboardingApp from '../../src/windows/onboarding/OnboardingApp.vue';
import { providePlatform } from '../../src/windows/platform';
import ClipboardTab from '../../src/windows/settings/components/ClipboardTab.vue';
import EditorTab from '../../src/windows/settings/components/EditorTab.vue';
import GeneralTab from '../../src/windows/settings/components/GeneralTab.vue';
import SettingsNav from '../../src/windows/settings/components/SettingsNav.vue';
import ShortcutsTab from '../../src/windows/settings/components/ShortcutsTab.vue';
import QuickCard from '../../src/windows/quick-card/components/QuickCard.vue';
import ToastStack from '../../src/windows/quick-card/components/ToastStack.vue';
import { accessibleName } from '../setup/a11y';
import { mountInBrowser } from '../setup/browser-mount';
import { clipboardOverview, settingsView } from '../setup/settings';
import { routeTauriEvents } from '../setup/tauri-events';

const MIN_TARGET = 36;
const saveFailed: ToastView = {
  id: 1,
  key: 'toast.saveFailed',
  params: { folder: 'Screenshots' },
  action: { id: 'chooseFolder', labelKey: 'toast.action.chooseFolder' },
};

function target(control: Element): Element {
  return control.matches('input[type="checkbox"]')
    ? (control.closest('label') ?? control)
    : control;
}

function smallTargets(root: Element): string[] {
  return [...root.querySelectorAll('button, a[href], input, select')]
    .map((control) => ({
      name: accessibleName(control),
      box: target(control).getBoundingClientRect(),
    }))
    .filter(({ box }) => box.width < MIN_TARGET || box.height < MIN_TARGET)
    .map(({ name, box }) => `${name} ${box.width}x${box.height}`);
}

const plugins = (locale: AppLocale = 'en') => [
  createPinia(),
  createAppI18n(locale),
  providePlatform('macos'),
];

function settings(screenRecording: PermissionView['screenRecording'] = 'notGranted'): void {
  const permission = { screenRecording, requestedThisSession: false };
  mountInBrowser(SettingsNav, { tab: 'general' }, plugins());
  mountInBrowser(GeneralTab, { view: settingsView({ permission }) }, plugins());
}

function settingsTab(
  tab: typeof ShortcutsTab | typeof EditorTab | typeof ClipboardTab,
  locale: AppLocale = 'en',
  view: SettingsView = settingsView(),
): HTMLElement {
  const content = document.createElement('div');
  content.style.width = '456px';
  document.body.append(content);
  const answers: Record<string, unknown> = {
    clipboard_overview: clipboardOverview({ readDenied: true }),
    running_apps: Array.from({ length: 30 }, (_, n) => ({ id: `app.${n}`, name: `App ${n}` })),
  };
  routeTauriEvents('settings', (name) => answers[name] ?? null);
  mountInBrowser(tab, { view }, plugins(locale), content);
  return content;
}

const tabs = [
  ['shortcuts', ShortcutsTab, 19],
  ['editor', EditorTab, 9],
  ['clipboard', ClipboardTab, 9],
] as const;

async function tabThrough(count: number): Promise<{ reached: string[]; withoutRing: string[] }> {
  const reached: string[] = [];
  const withoutRing: string[] = [];
  for (let step = 0; step < count; step += 1) {
    await userEvent.tab();
    const focused = document.activeElement ?? document.body;
    const name = accessibleName(focused);
    reached.push(name);
    const { outlineStyle, outlineWidth } = getComputedStyle(focused);
    if (outlineStyle !== 'solid' || outlineWidth !== '2px') withoutRing.push(name);
  }
  return { reached, withoutRing };
}

beforeAll(async () => {
  await page.viewport(720, 900);
  await document.fonts.ready;
});

describe('settings layout', () => {
  const statuses = ['granted', 'notGranted', 'notRequired'] as const;
  it.each(statuses)('row-min-height-44: permission %s', (status) => {
    settings(status);
    const heights = [...document.querySelectorAll('[data-test="row"]')].map(
      (row) => row.getBoundingClientRect().height,
    );
    expect(heights).toHaveLength(10);
    expect(heights.filter((height) => height < 44)).toEqual([]);
  });

  it('gives every control a target of at least 36 px', () => {
    settings();
    expect(smallTargets(document.body)).toEqual([]);
  });

  it('shortens a long save folder path but shows its last folder and the row label', () => {
    const view = settingsView({
      saveFolderParent: `~/${'Documents/Clients/'.repeat(6)}`,
      saveFolderName: 'Release screenshots',
    });
    const content = document.createElement('div');
    content.style.width = '456px';
    document.body.append(content);
    const plugins = [createPinia(), createAppI18n('en'), providePlatform('macos')];
    mountInBrowser(GeneralTab, { view }, plugins, content);
    const folder = content.querySelector<HTMLElement>('[data-test="folder"]');
    const parent = folder?.firstElementChild as HTMLElement;
    const name = folder?.lastElementChild as HTMLElement;
    const label = folder?.closest('.row')?.querySelector<HTMLElement>('.row__label');
    expect(parent.scrollWidth).toBeGreaterThan(parent.clientWidth);
    expect(name.textContent).toBe('Release screenshots');
    expect(name.scrollWidth).toBeLessThanOrEqual(name.clientWidth);
    expect(name.getBoundingClientRect().right).toBeLessThanOrEqual(
      folder?.getBoundingClientRect().right ?? 0,
    );
    expect(label?.getBoundingClientRect().width).toBeGreaterThan(80);
    expect(content.scrollWidth).toBeLessThanOrEqual(content.clientWidth);
  });

  it('tab-order-focus-visible', async () => {
    settings();
    const { reached, withoutRing } = await tabThrough(15);
    expect(reached).toEqual([
      'General',
      'Shortcuts',
      'Editor',
      'Clipboard',
      'About',
      'Copy to clipboard automatically',
      'Show preview card',
      'Show shutter animation',
      'Play shutter sound',
      'Change…',
      'File format',
      'File name',
      'App language',
      'Launch at login',
      'Open System Settings',
    ]);
    expect(withoutRing).toEqual([]);
  });
});

describe('shortcuts, editor and clipboard tab layout', () => {
  afterEach(clearMocks);

  it.each(tabs.flatMap((tab) => [[...tab, 'en'] as const, [...tab, 'tr'] as const]))(
    '%s tab: rows of 44 px, targets of 36 px and no overflow',
    (_name, component, rowCount, locale) => {
      const content = settingsTab(component, locale);
      const rows = [...content.querySelectorAll('[data-test="row"]')];
      const heights = rows.map((row) => row.getBoundingClientRect().height);
      expect(heights).toHaveLength(rowCount);
      expect(heights.filter((height) => height < 44)).toEqual([]);
      expect(smallTargets(content)).toEqual([]);
      expect(content.scrollWidth).toBeLessThanOrEqual(content.clientWidth);
      for (const label of content.querySelectorAll('.row__label')) {
        expect(label.getBoundingClientRect().width).toBeGreaterThan(50);
      }
    },
  );

  it('the thickness sample has its real size without moving the rows or the slider', async () => {
    const content = settingsTab(EditorTab);
    const slider = content.querySelector('[aria-label="Thickness"]') as HTMLInputElement;
    const line = content.querySelector('[data-test="stroke-sample"] > *') as Element;
    const height = content.getBoundingClientRect().height;
    const track = slider.getBoundingClientRect().toJSON();
    for (const pt of [1, 30, 60]) {
      slider.value = String(pt);
      slider.dispatchEvent(new Event('input'));
      await expect.poll(() => line.getBoundingClientRect().height).toBe(pt);
      expect(line.getBoundingClientRect().width).toBe(64);
      expect(content.getBoundingClientRect().height).toBe(height);
      expect(slider.getBoundingClientRect().toJSON()).toEqual(track);
    }
  });

  it('a shortcut is recorded with the keyboard alone and keeps its row height', async () => {
    const content = settingsTab(ShortcutsTab);
    await userEvent.tab();
    const cap = document.activeElement as HTMLElement;
    const rowHeight = () => cap.closest('.row')?.getBoundingClientRect().height;
    const resting = rowHeight();
    expect(cap.textContent).toContain('⌘⇧D');
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => cap.textContent).toContain('Press the keys…');
    expect(document.activeElement).toBe(cap);
    expect(smallTargets(content)).toEqual([]);
    expect(rowHeight()).toBe(resting);
    await userEvent.tab();
    expect(document.activeElement).toBe(cap);
  });

  it('a click starts recording and a click on cancel ends it', async () => {
    const content = settingsTab(ShortcutsTab);
    const cap = content.querySelector('.cap') as HTMLElement;
    await userEvent.click(cap);
    await expect.poll(() => cap.textContent).toContain('Press the keys…');
    expect(document.activeElement).toBe(cap);
    await userEvent.click(content.querySelector('[aria-label="Cancel recording"]') as Element);
    await expect.poll(() => cap.textContent).toContain('⌘⇧D');
    expect(document.activeElement).toBe(cap);
  });

  it('every editor setting is reached in order with a visible focus', async () => {
    settingsTab(EditorTab);
    const { reached, withoutRing } = await tabThrough(18);
    expect(reached).toEqual([
      'Gold',
      'Red',
      'Blue',
      'Green',
      'Black',
      'Custom color',
      'Thickness',
      'Font size',
      'Straight',
      'Curved',
      'Double-headed',
      'Pixelate',
      'Blur',
      'Solid',
      'Intensity',
      'Remember last tool and color',
      'Close editor after saving',
      'Save at 2× on Retina displays',
    ]);
    expect(withoutRing).toEqual([]);
  });
});

describe('every control once with Tab', () => {
  afterEach(clearMocks);

  it('in the shortcuts, down to the last key of a tool', async () => {
    const content = settingsTab(ShortcutsTab);
    const wanted = [...content.querySelectorAll('button, input, select')].map(accessibleName);
    expect(wanted.length).toBeGreaterThan(15);
    const { reached, withoutRing } = await tabThrough(wanted.length);
    expect(reached).toEqual(wanted);
    expect(withoutRing).toEqual([]);
  });

  it('in the popover for colour and thickness, which lets the focus go', async () => {
    const monitor = { x: 0, y: 0, width: 720, height: 900 };
    const host = mountInBrowser(
      ColorStrokePopover,
      { color: '#F2B544', stroke: 4, monitor },
      plugins(),
    );
    const after = document.createElement('button');
    after.textContent = 'After';
    after.tabIndex = 0;
    host.after(after);
    await userEvent.tab();
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => accessibleName(document.activeElement as Element)).toBe('Gold');
    const { reached, withoutRing } = await tabThrough(7);
    expect(reached).toEqual([
      'Red',
      'Blue',
      'Green',
      'Black',
      'Custom color',
      'Thickness',
      'After',
    ]);
    expect(withoutRing).toEqual([]);
    expect(host.querySelector('input')).toBeNull();
    after.remove();
  });
});

describe('clipboard tab in a real page', () => {
  const excludedApps = Array.from({ length: 8 }, (_, n) => ({
    id: `/Applications/Long/${n}.app`,
    name: `${'A very long app name '.repeat(6)}${n}`,
  }));

  afterEach(clearMocks);

  const named = (root: Element, name: string): HTMLElement => {
    const found = [...root.querySelectorAll<HTMLElement>('button')].find(
      (button) => accessibleName(button) === name,
    );
    if (!found) throw new Error(`no button named ${name}`);
    return found;
  };
  const ready = (content: Element) =>
    expect.poll(() => content.textContent).toContain('macOS is blocking');
  const dialog = () => document.querySelector('dialog') as HTMLDialogElement;

  it('every control is reached in order with a visible focus', async () => {
    const content = settingsTab(
      ClipboardTab,
      'en',
      settingsView({ clipboard: { excludedApps: [{ id: 'app.notes', name: 'Notes' }] } }),
    );
    await ready(content);
    const { reached, withoutRing } = await tabThrough(20);
    expect(reached).toEqual([
      'Bottom',
      'Top',
      'Left',
      'Right',
      'Panel size',
      'Save clipboard history',
      'Open System Settings',
      'Keep history',
      'Text',
      'Images',
      'Links',
      'Files',
      'Colors',
      'Make text in images searchable',
      'Play a sound when something is copied',
      'Hide card numbers, IBANs and access keys',
      "Don't save items copied from password managers",
      'Remove Notes',
      'Add app…',
      'Clear all history…',
    ]);
    expect(withoutRing).toEqual([]);
  });

  it('shows five excluded apps and scrolls to the others', async () => {
    const content = settingsTab(ClipboardTab, 'en', settingsView({ clipboard: { excludedApps } }));
    await ready(content);
    const list = content.querySelector('[data-test="excluded"]') as HTMLElement;
    const heights = [...list.children].map((row) => row.getBoundingClientRect().height);
    expect(heights).toEqual(Array.from({ length: 8 }, () => 40));
    expect(list.clientHeight).toBe(200);
    expect(list.scrollWidth).toBeLessThanOrEqual(list.clientWidth);
    expect(smallTargets(list)).toEqual([]);
    expect(content.scrollWidth).toBeLessThanOrEqual(content.clientWidth);
  });

  it.each([
    ['Clear all history…', 'Cancel', 3],
    ['Add app…', 'Choose another app…', 32],
  ])('%s keeps the focus in its dialog and gives it back', async (opener, first, controls) => {
    const content = settingsTab(ClipboardTab);
    await ready(content);
    named(content, opener).focus();
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => dialog()?.matches(':modal')).toBe(true);
    expect(accessibleName(document.activeElement as Element)).toBe(first);
    const enabled = () => dialog().querySelectorAll('button, input').length;
    await expect.poll(enabled).toBe(controls);
    expect(smallTargets(dialog())).toEqual([]);
    const { left, right, bottom } = dialog().getBoundingClientRect();
    expect([left >= 16, right <= window.innerWidth - 16, bottom <= window.innerHeight]).toEqual([
      true,
      true,
      true,
    ]);
    const outside: string[] = [];
    for (let step = 0; step <= controls; step += 1) {
      await userEvent.tab();
      const focused = document.activeElement as Element;
      if (!dialog().contains(focused)) outside.push(accessibleName(focused) || focused.tagName);
    }
    for (let step = 0; step <= controls; step += 1) {
      await userEvent.tab({ shift: true });
      const focused = document.activeElement as Element;
      if (!dialog().contains(focused)) outside.push(accessibleName(focused) || focused.tagName);
    }
    expect(outside).toEqual([]);
    await userEvent.keyboard('{Escape}');
    await expect.poll(dialog).toBeNull();
    expect(accessibleName(document.activeElement as Element)).toBe(opener);
  });
});

describe('quick card layout', () => {
  it('gives every card and toast control a target of at least 36 px', () => {
    mockConvertFileSrc('macos');
    const root = document.createElement('div');
    root.style.width = '380px';
    document.body.append(root);
    const plugins = [createAppI18n('en')];
    const card = { shotId: 1, width: 10, height: 10, status: { kind: 'copied' } };
    mountInBrowser(ToastStack, { toasts: [{ toast: saveFailed, error: null }] }, plugins, root);
    mountInBrowser(QuickCard, { card, error: null }, plugins, root);
    expect(root.querySelectorAll('button')).toHaveLength(7);
    expect(smallTargets(root)).toEqual([]);
  });
});

describe('onboarding layout', () => {
  const windowSize = { width: 520, height: 560 };

  afterEach(clearMocks);

  it.each(['en', 'tr'] as const)('fits its window without scrolling: %s', async (locale) => {
    await page.viewport(windowSize.width, windowSize.height);
    const missing: PermissionView = { screenRecording: 'notGranted', requestedThisSession: false };
    mockIPC(() => missing);
    const host = mountInBrowser(OnboardingApp, {}, [createAppI18n(locale)]);
    await vi.waitFor(() => expect(host.querySelectorAll('button')).toHaveLength(3));
    expect(host.querySelector('main')?.getBoundingClientRect().height).toBe(windowSize.height);
  });
});
