import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';
import Select from '../../../src/components/Select.vue';
import { missingAccessibleNames } from '../../setup/a11y';

const source = readFileSync(
  resolve(import.meta.dirname, '..', '..', '..', 'src', 'components', 'Select.vue'),
  'utf8',
);

const options = [
  { value: 'png', label: 'PNG' },
  { value: 'jpg', label: 'JPG' },
  { value: 'webp', label: 'WebP' },
];

describe('Select', () => {
  it('renders a named native select with the options', () => {
    const wrapper = mount(Select, { props: { label: 'File format', options, modelValue: 'jpg' } });
    const select = wrapper.get('select');
    expect(select.attributes('aria-label')).toBe('File format');
    expect(wrapper.findAll('option').map((o) => [o.attributes('value'), o.text()])).toEqual([
      ['png', 'PNG'],
      ['jpg', 'JPG'],
      ['webp', 'WebP'],
    ]);
    expect((select.element as HTMLSelectElement).value).toBe('jpg');
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
  });

  it('emits the chosen value', async () => {
    const wrapper = mount(Select, { props: { label: 'File format', options, modelValue: 'png' } });
    await wrapper.get('select').setValue('webp');
    expect(wrapper.emitted('update:modelValue')).toEqual([['webp']]);
  });

  it('can be disabled', () => {
    const wrapper = mount(Select, {
      props: { label: 'File format', options, modelValue: 'png', disabled: true },
    });
    expect(wrapper.get('select').attributes('disabled')).toBeDefined();
  });

  it('is at least 32px high with token colours', () => {
    expect(source).toMatch(/min-block-size:\s*32px/);
    expect(source).toMatch(/background:\s*var\(--surface-control\)/);
    expect(source).toMatch(/accent-color:\s*var\(--color-accent\)/);
  });
});
