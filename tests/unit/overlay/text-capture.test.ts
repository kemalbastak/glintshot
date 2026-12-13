import { mount } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';
import { createAppI18n } from '../../../src/i18n';
import ReadingPill from '../../../src/windows/overlay/components/ReadingPill.vue';
import TextToolbar from '../../../src/windows/overlay/components/TextToolbar.vue';
import { accessibleName, missingAccessibleNames } from '../../setup/a11y';

const props = {
  monitor: { x: 0, y: 0, width: 1728, height: 1117 },
  selection: { x: 400, y: 210, width: 560, height: 340 },
};

afterEach(() => {
  document.body.replaceChildren();
});

describe('text toolbar', () => {
  it.each([
    ['en', ['Cancel', 'Copy text'], 'Capture text'],
    ['tr', ['İptal', 'Metni kopyala'], 'Metni yakala'],
  ] as const)('names its two controls and itself in %s', (locale, controls, name) => {
    const wrapper = mount(TextToolbar, { props, global: { plugins: [createAppI18n(locale)] } });
    const buttons = wrapper.findAll('button');
    expect(buttons.map((button) => accessibleName(button.element))).toEqual(controls);
    expect(buttons[1]?.classes()).toContain('btn--primary');
    expect(wrapper.attributes('role')).toBe('toolbar');
    expect(accessibleName(wrapper.element)).toBe(name);
    expect(missingAccessibleNames(wrapper.element)).toEqual([]);
  });

  it('asks for the text with its primary button', async () => {
    const wrapper = mount(TextToolbar, { props, global: { plugins: [createAppI18n('en')] } });
    for (const button of wrapper.findAll('button')) await button.trigger('click');
    expect(wrapper.emitted()).toMatchObject({ cancel: [[]], finish: [['ocr']] });
  });
});

describe('reading pill', () => {
  it.each([
    ['en', 'Reading text …', 'Esc: cancel'],
    ['tr', 'Metin okunuyor …', 'Esc: iptal'],
  ] as const)('announces the reading and how to stop it in %s', async (locale, text, cancel) => {
    const wrapper = mount(ReadingPill, { props, global: { plugins: [createAppI18n(locale)] } });
    expect(wrapper.attributes('role')).toBe('status');
    expect(wrapper.text()).toContain(text);
    const button = wrapper.get('button');
    expect(accessibleName(button.element)).toBe(cancel);
    await button.trigger('click');
    expect(wrapper.emitted()).toMatchObject({ cancel: [[]] });
  });
});
