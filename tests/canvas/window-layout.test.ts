import { clearMocks, mockConvertFileSrc, mockIPC } from '@tauri-apps/api/mocks';
import { createPinia } from 'pinia';
import { page, userEvent } from 'vitest/browser';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import '../../src/styles/base.css';
import { createAppI18n } from '../../src/i18n';
import type { PermissionView, ToastView } from '../../src/ipc/types';
import OnboardingApp from '../../src/windows/onboarding/OnboardingApp.vue';
import GeneralTab from '../../src/windows/settings/components/GeneralTab.vue';
import SettingsNav from '../../src/windows/settings/components/SettingsNav.vue';
import QuickCard from '../../src/windows/quick-card/components/QuickCard.vue';
import ToastStack from '../../src/windows/quick-card/components/ToastStack.vue';
import { accessibleName } from '../setup/a11y';
import { mountInBrowser } from '../setup/browser-mount';
import { settingsView } from '../setup/settings';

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

function settings(screenRecording: PermissionView['screenRecording'] = 'notGranted'): void {
  const permission = { screenRecording, requestedThisSession: false };
  const plugins = [createPinia(), createAppI18n('en')];
  mountInBrowser(SettingsNav, {}, plugins);
  mountInBrowser(GeneralTab, { view: settingsView({ permission }) }, plugins);
}

beforeAll(async () => {
  await page.viewport(720, 900);
  await document.fonts.ready;
});

describe('settings layout', () => {
  it.each(['granted', 'notGranted'] as const)('row-min-height-44: permission %s', (status) => {
    settings(status);
    const heights = [...document.querySelectorAll('[data-test="row"]')].map(
      (row) => row.getBoundingClientRect().height,
    );
    expect(heights).toHaveLength(9);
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
    mountInBrowser(GeneralTab, { view }, [createPinia(), createAppI18n('en')], content);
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
    const reached: string[] = [];
    const withoutRing: string[] = [];
    for (let step = 0; step < 10; step += 1) {
      await userEvent.tab();
      const focused = document.activeElement ?? document.body;
      const name = accessibleName(focused);
      reached.push(name);
      const { outlineStyle, outlineWidth } = getComputedStyle(focused);
      if (outlineStyle !== 'solid' || outlineWidth !== '2px') withoutRing.push(name);
    }
    expect(reached).toEqual([
      'General',
      'Copy to clipboard automatically',
      'Show preview card',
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
