import { createPinia } from 'pinia';
import { page } from 'vitest/browser';
import { beforeAll, describe, expect, it } from 'vitest';
import '../../../src/styles/base.css';
import { createAppI18n, type AppI18n, type MessageSchema } from '../../../src/i18n';
import en from '../../../src/locales/en.json';
import HintPill from '../../../src/windows/overlay/components/HintPill.vue';
import InlineToolbar from '../../../src/windows/overlay/components/InlineToolbar.vue';
import { idleView } from '../../../src/windows/overlay/session';
import GeneralTab from '../../../src/windows/settings/components/GeneralTab.vue';
import { mountInBrowser } from '../../setup/browser-mount';
import { settingsView } from '../../setup/settings';

const SETTINGS_WINDOW = { width: 720, height: 560 };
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
    mountInBrowser(GeneralTab, { view }, [createPinia(), pseudoI18n()], content);
    expect(content.textContent).toContain('Launchéé');
    expect(content.querySelectorAll('[data-test="row"]')).toHaveLength(9);
    expect(clipped(content)).toEqual([]);
  });

  it.each(['area', 'window'])('overlay hint pill in %s mode', (mode) => {
    const props = { phase: 'selecting', platform: 'macos', mode };
    const host = mountInBrowser(HintPill, props, [pseudoI18n()]);
    const pill = host.firstElementChild as Element;
    expect(pill.textContent).toContain('Spaceéé');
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
});
