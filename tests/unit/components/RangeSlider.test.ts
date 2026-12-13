import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';
import RangeSlider from '../../../src/components/RangeSlider.vue';

const slider = () =>
  mount(RangeSlider, { props: { label: 'Intensity', min: 1, max: 10, value: 4 } });

describe('RangeSlider', () => {
  it('names the slider and shows its value', () => {
    const wrapper = slider();
    expect(wrapper.get('input').attributes()).toMatchObject({
      'aria-label': 'Intensity',
      min: '1',
      max: '10',
      step: '1',
      tabindex: '0',
    });
    expect(wrapper.get('input').element.value).toBe('4');
    expect(wrapper.get('output').text()).toBe('4');
  });

  it('emits a number when it is let go and not while it moves', async () => {
    const wrapper = slider();
    wrapper.get('input').element.value = '7';
    await wrapper.get('input').trigger('input');
    expect(wrapper.get('output').text()).toBe('7');
    expect(wrapper.emitted('change')).toBeUndefined();
    await wrapper.get('input').trigger('change');
    expect(wrapper.emitted('change')).toEqual([[7]]);
  });

  it('emits nothing when it returns to its value', async () => {
    const wrapper = slider();
    await wrapper.get('input').setValue('4');
    expect(wrapper.emitted('change')).toBeUndefined();
  });

  it('follows a value set from outside', async () => {
    const wrapper = slider();
    await wrapper.setProps({ value: 9 });
    expect(wrapper.get('input').element.value).toBe('9');
    expect(wrapper.get('output').text()).toBe('9');
  });
});
