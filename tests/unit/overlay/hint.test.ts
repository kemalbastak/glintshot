import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';
import { createAppI18n } from '../../../src/i18n';
import type { CaptureIntent, OverlayMode, Platform } from '../../../src/ipc/types';
import en from '../../../src/locales/en.json';
import tr from '../../../src/locales/tr.json';
import HintPill from '../../../src/windows/overlay/components/HintPill.vue';

type Phase = 'selecting' | 'selected';

function segments(
  phase: Phase,
  platform: Platform,
  i18n = createAppI18n('en'),
  mode: OverlayMode = 'area',
  intent: CaptureIntent = 'capture',
) {
  const wrapper = mount(HintPill, {
    props: { phase, platform, mode, intent },
    global: { plugins: [i18n] },
  });
  return wrapper
    .findAll('[data-segment]')
    .map((segment) => [segment.get('b').text(), segment.get('span').text()]);
}

describe('hint pill', () => {
  it('hint-pill-segments-per-state', () => {
    expect(segments('selecting', 'macos')).toEqual([
      ['Drag', 'select area'],
      ['Space', 'window mode'],
      ['Shift', 'keep ratio'],
      ['Esc', 'cancel'],
    ]);
    expect(segments('selecting', 'macos', createAppI18n('en'), 'window')).toEqual([
      ['Click', 'select window'],
      ['Space', 'area mode'],
      ['Esc', 'area mode'],
    ]);
    expect(segments('selected', 'macos', createAppI18n('en'), 'window')).toEqual(
      segments('selected', 'macos'),
    );
    expect(segments('selected', 'macos')).toEqual([
      ['Enter', 'done'],
      ['⌘Z', 'undo'],
      ['⌘C', 'copy & close'],
      ['Esc', 'cancel'],
    ]);
    expect(segments('selected', 'windows').map(([key]) => key)).toEqual([
      'Enter',
      'Ctrl+Z',
      'Ctrl+C',
      'Esc',
    ]);
  });

  it('offers only copying the text and cancelling once a text capture has a selection', () => {
    const shown = (locale: 'en' | 'tr', phase: Phase) =>
      segments(phase, 'macos', createAppI18n(locale), 'area', 'text');
    expect(shown('en', 'selected')).toEqual([
      ['Enter', 'copy text'],
      ['Esc', 'cancel'],
    ]);
    expect(shown('tr', 'selected')).toEqual([
      ['Enter', 'metni kopyala'],
      ['Esc', 'iptal'],
    ]);
    expect(shown('en', 'selecting')).toEqual(segments('selecting', 'macos'));
  });

  it('takes every key name from the catalog', () => {
    const i18n = createAppI18n('en');
    i18n.global.mergeLocaleMessage('en', {
      'key.drag': 'k1',
      'key.shift': 'k2',
      'key.esc': 'k3',
      'key.enter': 'k4',
      'key.mod.macos': 'k5',
      'key.space': 'k6',
      'key.click': 'k7',
    });
    const keys = (phase: Phase, mode?: OverlayMode) =>
      segments(phase, 'macos', i18n, mode).map(([key]) => key);
    expect(keys('selecting')).toEqual(['k1', 'k6', 'k2', 'k3']);
    expect(keys('selecting', 'window')).toEqual(['k7', 'k6', 'k3']);
    expect(keys('selected')).toEqual(['k4', 'k5Z', 'k5C', 'k3']);
  });

  it('has every hint and key name in Turkish', () => {
    const used = Object.keys(en).filter((key) => /^(?:hint|key)\./.test(key));
    expect(used.length).toBeGreaterThan(10);
    for (const key of used) expect((tr as Record<string, string>)[key], key).toBeTruthy();
    expect(segments('selected', 'macos', createAppI18n('tr')).map(([, text]) => text)).toEqual([
      'tamam',
      'geri al',
      'kopyala ve kapat',
      'iptal',
    ]);
    expect(segments('selecting', 'macos', createAppI18n('tr'))).toEqual([
      ['Sürükle', 'alan seç'],
      ['Boşluk', 'pencere modu'],
      ['Shift', 'oranı koru'],
      ['Esc', 'iptal'],
    ]);
    expect(segments('selecting', 'macos', createAppI18n('tr'), 'window')).toEqual([
      ['Tıkla', 'pencere seç'],
      ['Boşluk', 'alan modu'],
      ['Esc', 'alan modu'],
    ]);
  });
});
