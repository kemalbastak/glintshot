import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import IconButton from '../../../src/components/IconButton.vue';
import { missingAccessibleNames } from '../../setup/a11y';

const source = readFileSync(
  resolve(import.meta.dirname, '..', '..', '..', 'src', 'components', 'IconButton.vue'),
  'utf8',
);

afterEach(() => {
  vi.restoreAllMocks();
});

describe('IconButton', () => {
  it('names the button from the required label prop', () => {
    const wrapper = mount(IconButton, { props: { label: 'Close', icon: 'close' } });
    const button = wrapper.get('button');
    expect(button.attributes('aria-label')).toBe('Close');
    expect(button.attributes('type')).toBe('button');
    expect(button.find('svg[aria-hidden="true"]').exists()).toBe(true);
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
  });

  it('declares label as a required prop', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    mount(IconButton, { props: { icon: 'close' } as never });
    expect(
      warn.mock.calls.some((call) => String(call[0]).includes('Missing required prop: "label"')),
    ).toBe(true);
  });

  it('emits click and honours disabled and pressed', async () => {
    const wrapper = mount(IconButton, {
      props: { label: 'Rectangle', icon: 'rect', pressed: true },
    });
    await wrapper.get('button').trigger('click');
    expect(wrapper.emitted('click')).toHaveLength(1);
    expect(wrapper.get('button').attributes('aria-pressed')).toBe('true');
    await wrapper.setProps({ disabled: true, pressed: undefined });
    expect(wrapper.get('button').attributes('disabled')).toBeDefined();
    expect(wrapper.get('button').attributes('aria-pressed')).toBeUndefined();
  });

  it('is a 36x36 hit target with token colours and radius', () => {
    expect(source).toMatch(/inline-size:\s*var\(--hit-36\)/);
    expect(source).toMatch(/block-size:\s*var\(--hit-36\)/);
    expect(source).toMatch(/border-radius:\s*var\(--r-8\)/);
  });
});
