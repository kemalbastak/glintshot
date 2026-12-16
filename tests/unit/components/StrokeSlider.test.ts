import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';
import StrokeSlider from '../../../src/components/StrokeSlider.vue';

describe('StrokeSlider', () => {
  it('shows the line in its real size, also while the slider moves', async () => {
    const wrapper = mount(StrokeSlider, { props: { label: 'Thickness', value: 1 } });
    const input = wrapper.get('input');
    const line = wrapper.get<HTMLElement>('[data-test="stroke-sample"] > *');
    expect(line.element.style.blockSize).toBe('1px');
    for (const pt of [30, 60]) {
      input.element.value = String(pt);
      await input.trigger('input');
      expect(line.element.style.blockSize).toBe(`${pt}px`);
      expect(input.attributes('aria-valuetext')).toBe(`${pt} pt`);
    }
    expect(input.attributes()).toMatchObject({ 'aria-label': 'Thickness', min: '1', max: '60' });
    expect(wrapper.emitted('input')).toEqual([[30], [60]]);
    expect(wrapper.emitted('change')).toBeUndefined();
    await input.trigger('change');
    expect(wrapper.emitted('change')).toEqual([[60]]);
  });
});
