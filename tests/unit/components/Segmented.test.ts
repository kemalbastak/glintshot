import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';
import Segmented from '../../../src/components/Segmented.vue';

const options = [
  { value: 'a', label: 'First' },
  { value: 'b', label: 'Second' },
  { value: 'c', label: 'Later', disabled: true },
];

const segmented = (modelValue: string) =>
  mount(Segmented, { props: { label: 'Choice', options, modelValue, hintId: 'hint' } });

describe('Segmented', () => {
  it('is a named group of buttons that marks the current one', () => {
    const wrapper = segmented('b');
    expect(wrapper.attributes()).toMatchObject({ role: 'group', 'aria-label': 'Choice' });
    expect(
      wrapper
        .findAll('button')
        .map((b) => [b.text(), b.attributes('aria-pressed'), b.attributes('tabindex')]),
    ).toEqual([
      ['First', 'false', '0'],
      ['Second', 'true', '0'],
      ['Later', 'false', '0'],
    ]);
  });

  it('emits another option once and never the current or an unavailable one', async () => {
    const wrapper = segmented('b');
    const [first, second, later] = wrapper.findAll('button');
    await second?.trigger('click');
    await later?.trigger('click');
    expect(wrapper.emitted('update:modelValue')).toBeUndefined();
    await first?.trigger('click');
    expect(wrapper.emitted('update:modelValue')).toEqual([['a']]);
  });

  it('explains only the unavailable option', () => {
    const attributes = segmented('c')
      .findAll('button')
      .map((b) => [b.attributes('aria-disabled'), b.attributes('aria-describedby')]);
    expect(attributes).toEqual([
      [undefined, undefined],
      [undefined, undefined],
      ['true', 'hint'],
    ]);
  });

  it('draws the icon of an option before its label and leaves the others as they are', () => {
    const wrapper = mount(Segmented, {
      props: {
        label: 'Choice',
        options: [
          { value: 'a', label: 'First', icon: 'dockLeft' as const },
          { value: 'b', label: 'Second' },
        ],
        modelValue: 'b',
      },
    });
    const [first, second] = wrapper.findAll('button');
    expect(first?.get('svg').attributes('width')).toBe('14');
    expect(first?.element.lastChild?.textContent?.trim()).toBe('First');
    expect(first?.text()).toBe('First');
    expect(second?.element.textContent).toBe('Second');
    expect(second?.find('svg').exists()).toBe(false);
    expect(second?.classes()).toEqual(['segmented__option']);
  });
});
