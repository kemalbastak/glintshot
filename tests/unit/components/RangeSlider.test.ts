import { mount } from '@vue/test-utils';
import { describe, expect, it, vi } from 'vitest';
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

  describe.each([
    ['keeps its value', false],
    ['follows each input', true],
  ])('in a parent that %s', (_name, follows) => {
    function dragged() {
      const wrapper = slider();
      const { element } = wrapper.get('input');
      const fire = async (type: 'input' | 'change', value: number) => {
        element.value = String(value);
        element.dispatchEvent(new Event(type));
        if (follows) await wrapper.setProps({ value });
      };
      return { wrapper, fire };
    }

    it('reports every step and one change per drag', async () => {
      const { wrapper, fire } = dragged();
      await fire('input', 5);
      await fire('input', 9);
      await fire('change', 9);
      expect(wrapper.emitted('input')).toEqual([[5], [9]]);
      expect(wrapper.emitted('change')).toEqual([[9]]);
    });

    it('reports no change when the drag ends where it began', async () => {
      const { wrapper, fire } = dragged();
      for (const value of [5, 4]) await fire('input', value);
      await fire('change', 4);
      expect(wrapper.emitted('change')).toBeUndefined();
      await fire('input', 6);
      await fire('change', 6);
      expect(wrapper.emitted('change')).toEqual([[6]]);
    });
  });

  it('a value set from outside during a drag is where the drag goes on from', async () => {
    const wrapper = slider();
    const input = wrapper.get('input');
    input.element.value = '7';
    await input.trigger('input');
    await wrapper.setProps({ value: 2 });
    expect(input.element.value).toBe('2');
    await input.trigger('change');
    expect(wrapper.emitted('change')).toBeUndefined();
  });

  it('takes a drag back when it goes away under the pointer', async () => {
    const onInput = vi.fn();
    const wrapper = mount(RangeSlider, {
      props: { label: 'Intensity', min: 1, max: 10, value: 4, onInput },
    });
    wrapper.get('input').element.value = '7';
    await wrapper.get('input').trigger('input');
    wrapper.unmount();
    expect(onInput.mock.calls).toEqual([[7], [4]]);
    onInput.mockClear();
    slider().unmount();
    expect(onInput).not.toHaveBeenCalled();
  });

  it('can be switched off, out of reach of the keyboard, and keeps its value', async () => {
    const wrapper = slider();
    const input = wrapper.get('input');
    expect(input.attributes('aria-disabled')).toBeUndefined();
    await wrapper.setProps({ disabled: true });
    expect(input.element.disabled).toBe(true);
    expect(input.attributes('aria-disabled')).toBe('true');
    expect(wrapper.get('output').text()).toBe('4');
    await wrapper.setProps({ disabled: false });
    expect(input.element.disabled).toBe(false);
    expect(input.element.value).toBe('4');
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

  it('says the unit after the number, also while it moves, and only if it has one', async () => {
    const wrapper = slider();
    const input = wrapper.get('input');
    expect(input.attributes('aria-valuetext')).toBeUndefined();
    await wrapper.setProps({ suffix: 'px' });
    expect(wrapper.get('output').text()).toBe('4 px');
    expect(input.attributes('aria-valuetext')).toBe('4 px');
    input.element.value = '7';
    await input.trigger('input');
    expect(wrapper.get('output').text()).toBe('7 px');
    expect(input.attributes('aria-valuetext')).toBe('7 px');
  });
});
