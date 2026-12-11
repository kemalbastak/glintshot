import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';
import Toggle from '../../../src/components/Toggle.vue';
import { missingAccessibleNames } from '../../setup/a11y';

const source = readFileSync(
  resolve(import.meta.dirname, '..', '..', '..', 'src', 'components', 'Toggle.vue'),
  'utf8',
);

describe('Toggle', () => {
  it('is a labelled native checkbox bound to v-model', async () => {
    const wrapper = mount(Toggle, {
      props: { label: 'Copy to clipboard automatically', modelValue: false },
    });
    const input = wrapper.get('input');
    expect(input.attributes('type')).toBe('checkbox');
    expect((input.element as HTMLInputElement).checked).toBe(false);
    expect(wrapper.text()).toContain('Copy to clipboard automatically');
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
    await input.setValue(true);
    expect(wrapper.emitted('update:modelValue')).toEqual([[true]]);
  });

  it('reflects model changes and disabled state', async () => {
    const wrapper = mount(Toggle, { props: { label: 'Launch at login', modelValue: true } });
    expect((wrapper.get('input').element as HTMLInputElement).checked).toBe(true);
    await wrapper.setProps({ modelValue: false, disabled: true });
    expect((wrapper.get('input').element as HTMLInputElement).checked).toBe(false);
    expect(wrapper.get('input').attributes('disabled')).toBeDefined();
  });

  it('uses an 18px accent checkbox inside a 36px row', () => {
    expect(source).toMatch(/inline-size:\s*18px/);
    expect(source).toMatch(/block-size:\s*18px/);
    expect(source).toMatch(/accent-color:\s*var\(--color-accent\)/);
    expect(source).toMatch(/min-block-size:\s*var\(--hit-36\)/);
  });
});
