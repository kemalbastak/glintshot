import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { mount } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';
import { createAppI18n, type AppLocale } from '../../../src/i18n';
import { idleView } from '../../../src/windows/overlay/session';
import InlineToolbar from '../../../src/windows/overlay/components/InlineToolbar.vue';
import { accessibleName, missingAccessibleNames } from '../../setup/a11y';

const monitor = { x: 0, y: 0, width: 1728, height: 1117 };
const selection = { x: 400, y: 210, width: 560, height: 340 };
const source = readFileSync(
  resolve(import.meta.dirname, '../../../src/windows/overlay/components/InlineToolbar.vue'),
  'utf8',
);

function toolbar(over: Partial<typeof idleView.snapshot> = {}, locale: AppLocale = 'en') {
  return mount(InlineToolbar, {
    props: { selection, monitor, snapshot: { ...idleView.snapshot, ...over } },
    global: { plugins: [createAppI18n(locale)] },
    attachTo: document.body,
  });
}

afterEach(() => {
  document.body.replaceChildren();
});

describe('inline toolbar', () => {
  it('toolbar-order-excluded-aria-min-size', () => {
    const wrapper = toolbar();
    const names = wrapper.findAll('button').map((button) => accessibleName(button.element));
    expect(names).toEqual([
      'Cancel',
      'Select',
      'Rectangle',
      'Ellipse',
      'Line',
      'Arrow',
      'Pen',
      'Highlighter',
      'Mosaic',
      'Text',
      'Numbered step',
      'Insert image',
      'Color and stroke',
      'Undo',
      'Copy text',
      'Pin',
      'Save',
      'Copy',
      'Done',
    ]);
    const turkish = toolbar({}, 'tr').findAll('button');
    expect(turkish.map((button) => accessibleName(button.element))).toEqual([
      'İptal',
      'Seç',
      'Dikdörtgen',
      'Elips',
      'Çizgi',
      'Ok',
      'Kalem',
      'Vurgu kalemi',
      'Mozaik',
      'Metin',
      'Numaralı adım',
      'Resim ekle',
      'Renk ve kalınlık',
      'Geri al',
      'Metni kopyala',
      'Sabitle',
      'Kaydet',
      'Kopyala',
      'Tamam',
    ]);
    expect(wrapper.findAll('[role="separator"], .separator')).toHaveLength(4);
    expect(source).toMatch(/min-block-size:\s*var\(--hit-36\)/);
    expect(source).toMatch(/margin-inline-start:\s*6px/);
  });

  it('toolbar-no-missing-names', async () => {
    for (const locale of ['en', 'tr'] as const) {
      const wrapper = toolbar({}, locale);
      expect(wrapper.attributes('role')).toBe('toolbar');
      await wrapper.get('[aria-expanded]').trigger('click');
      expect(wrapper.findAll('button').length).toBeGreaterThan(15);
      expect(missingAccessibleNames(wrapper.element as Element), locale).toEqual([]);
    }
  });

  it('marks only the active tool as pressed and disables undo without history', () => {
    const wrapper = toolbar({ tool: 'arrow' });
    const pressed = wrapper.findAll('[aria-pressed="true"]');
    expect(pressed.map((button) => button.attributes('aria-label'))).toEqual(['Arrow']);
    expect(wrapper.get('[aria-label="Select"]').attributes('aria-pressed')).toBe('false');
    expect(wrapper.get('[aria-label="Insert image"]').attributes('aria-pressed')).toBeUndefined();
    expect(wrapper.get('[aria-label="Undo"]').attributes('disabled')).toBeDefined();
    const undoable = toolbar({ canUndo: true });
    expect(undoable.get('[aria-label="Undo"]').attributes('disabled')).toBeUndefined();
  });

  it('emits one intent per control', async () => {
    const wrapper = toolbar({ canUndo: true });
    const tools = ['Cancel', 'Select', 'Mosaic', 'Insert image', 'Undo'];
    for (const name of [...tools, 'Copy text', 'Pin', 'Save', 'Copy']) {
      await wrapper.get(`[aria-label="${name}"]`).trigger('click');
    }
    const buttons = wrapper.findAll('button');
    await buttons[buttons.length - 1]?.trigger('click');
    expect(wrapper.emitted()).toMatchObject({
      cancel: [[]],
      tool: [['select'], ['mosaic'], ['image']],
      undo: [[]],
      finish: [['ocr'], ['pin'], ['save'], ['copy'], ['done']],
    });
  });

  it.each([
    ['en', 'Arrow style', ['Straight', 'Curved', 'Double-headed']],
    ['tr', 'Ok stili', ['Düz', 'Eğri', 'Çift uçlu']],
  ] as const)(
    'offers the arrow styles only for a selected arrow: %s',
    async (locale, label, styles) => {
      expect(toolbar({ selected: 4 }, locale).find(`[aria-label="${label}"]`).exists()).toBe(false);
      const wrapper = toolbar({ selected: 4, selectedArrow: 'curved' }, locale);
      const names = wrapper.findAll('button').map((button) => accessibleName(button.element));
      expect(names.slice(13, 16)).toEqual(styles);
      expect(wrapper.findAll('.separator')).toHaveLength(5);
      expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
      const group = wrapper.get(`[role="group"][aria-label="${label}"]`);
      const buttons = group.findAll('button');
      expect(buttons.map((b) => b.attributes('aria-pressed'))).toEqual(['false', 'true', 'false']);
      for (const button of buttons) await button.trigger('click');
      expect(wrapper.emitted('arrowStyle')).toEqual([['straight'], ['curved'], ['double']]);
    },
  );

  it('sits where the placement rule puts it', () => {
    const { style } = toolbar().element as HTMLElement;
    expect([style.left, style.top]).toEqual(['680px', '558px']);
  });
});
