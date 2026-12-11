import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';
import Button from '../../../src/components/Button.vue';

const source = readFileSync(
  resolve(import.meta.dirname, '..', '..', '..', 'src', 'components', 'Button.vue'),
  'utf8',
);

describe('Button', () => {
  it('renders a secondary 36px type=button by default with slot text', () => {
    const wrapper = mount(Button, { slots: { default: 'Change…' } });
    const button = wrapper.get('button');
    expect(button.text()).toBe('Change…');
    expect(button.attributes('type')).toBe('button');
    expect(button.classes()).toEqual(expect.arrayContaining(['btn', 'btn--secondary', 'btn--md']));
  });

  it.each(['primary', 'secondary', 'danger'] as const)('applies the %s variant', (variant) => {
    const wrapper = mount(Button, { props: { variant, size: 'lg' }, slots: { default: 'Go' } });
    expect(wrapper.get('button').classes()).toEqual(
      expect.arrayContaining([`btn--${variant}`, 'btn--lg']),
    );
  });

  it('emits click unless disabled', async () => {
    const wrapper = mount(Button, { slots: { default: 'Save' } });
    await wrapper.get('button').trigger('click');
    expect(wrapper.emitted('click')).toHaveLength(1);
    await wrapper.setProps({ disabled: true });
    expect(wrapper.get('button').attributes('disabled')).toBeDefined();
  });

  it('uses token sizes and colours', () => {
    expect(source).toMatch(/\.btn--md\s*\{[^}]*min-block-size:\s*var\(--hit-36\)/);
    expect(source).toMatch(/\.btn--lg\s*\{[^}]*min-block-size:\s*var\(--hit-44\)/);
    expect(source).toMatch(/\.btn--primary\s*\{[^}]*background:\s*var\(--color-accent\)/);
    expect(source).toMatch(/\.btn--primary\s*\{[^}]*color:\s*var\(--color-on-accent\)/);
    expect(source).toMatch(/\.btn--danger\s*\{[^}]*color:\s*var\(--danger-text\)/);
  });
});
