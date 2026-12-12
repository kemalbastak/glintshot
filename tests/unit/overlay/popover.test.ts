import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { PALETTE } from '../../../src/annotation';
import { createAppI18n } from '../../../src/i18n';
import ColorStrokePopover from '../../../src/windows/overlay/components/ColorStrokePopover.vue';

const monitor = { x: 0, y: 0, width: 1728, height: 1117 };
const source = readFileSync(
  resolve(import.meta.dirname, '../../../src/windows/overlay/components/ColorStrokePopover.vue'),
  'utf8',
);

function popover(color: string = PALETTE.gold) {
  const wrapper = mount(ColorStrokePopover, {
    props: { color, stroke: 'medium', monitor },
    global: { plugins: [createAppI18n('en')] },
    attachTo: document.body,
  });
  const trigger = wrapper.get('[aria-expanded]');
  const open = () => trigger.trigger('keydown', { key: 'Enter' });
  const press = async (key: string) => {
    document.activeElement?.dispatchEvent(
      new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
  };
  const focused = () => document.activeElement?.getAttribute('aria-label');
  return { wrapper, trigger, open, press, focused };
}

afterEach(() => {
  vi.restoreAllMocks();
  document.body.replaceChildren();
});

describe('colour and stroke popover', () => {
  it('popover-keyboard', async () => {
    const { wrapper, trigger, open, press, focused } = popover(PALETTE.red);
    expect(trigger.attributes('aria-expanded')).toBe('false');
    await open();
    expect(trigger.attributes('aria-expanded')).toBe('true');
    expect(focused()).toBe('Red');
    await press('ArrowRight');
    expect(focused()).toBe('Blue');
    await press('ArrowLeft');
    await press('ArrowLeft');
    expect(focused()).toBe('Gold');
    await press('ArrowUp');
    expect(focused()).toBe('Thick');
    await press('ArrowDown');
    expect(focused()).toBe('Gold');
    await press('Escape');
    expect(trigger.attributes('aria-expanded')).toBe('false');
    expect(wrapper.find('[role="group"]').exists()).toBe(false);
    expect(document.activeElement).toBe(trigger.element);
  });

  it('keeps its keys away from the overlay shortcuts', async () => {
    const leaked: string[] = [];
    const listen = (event: KeyboardEvent): void => void leaked.push(event.key);
    window.addEventListener('keydown', listen);
    const { open, press } = popover();
    await open();
    for (const key of ['ArrowRight', 'Enter', 'r', 'Escape']) await press(key);
    window.removeEventListener('keydown', listen);
    expect(leaked).toEqual([]);
  });

  it('closes on Escape from its own trigger without reaching the overlay', async () => {
    const leaked: string[] = [];
    const listen = (event: KeyboardEvent): void => void leaked.push(event.key);
    window.addEventListener('keydown', listen);
    const { trigger, open, press } = popover();
    await open();
    (trigger.element as HTMLElement).focus();
    await press('Escape');
    expect(trigger.attributes('aria-expanded')).toBe('false');
    expect(leaked).toEqual([]);
    await press('Escape');
    window.removeEventListener('keydown', listen);
    expect(leaked).toEqual(['Escape']);
  });

  it('stops watching for outside presses when it unmounts open', async () => {
    const watchers = new Set<unknown>();
    const add = vi.spyOn(document, 'addEventListener');
    const remove = vi.spyOn(document, 'removeEventListener');
    const { wrapper, open } = popover();
    await open();
    for (const [type, listener] of add.mock.calls)
      if (type === 'pointerdown') watchers.add(listener);
    expect(watchers.size).toBe(1);
    wrapper.unmount();
    for (const [type, listener] of remove.mock.calls) {
      if (type === 'pointerdown') watchers.delete(listener);
    }
    expect(watchers.size).toBe(0);
  });

  it('offers the palette and the three strokes and marks the current ones', async () => {
    const { wrapper, trigger, open } = popover('#4c9aff');
    expect((trigger.get('.dot').element as HTMLElement).style.background).toBe('#4c9aff');
    await open();
    const pressed = wrapper.findAll('[aria-pressed="true"]');
    expect(pressed.map((button) => button.attributes('aria-label'))).toEqual(['Blue', 'Medium']);
    for (const name of ['Gold', 'Red', 'Blue', 'Green', 'Black', 'Thin', 'Medium', 'Thick']) {
      await wrapper.get(`[aria-label="${name}"]`).trigger('click');
    }
    expect(wrapper.emitted('color')).toEqual(Object.values(PALETTE).map((color) => [color]));
    expect(wrapper.emitted('stroke')).toEqual([['thin'], ['medium'], ['thick']]);
    expect(source).toMatch(/inline-size:\s*var\(--hit-36\)/);
  });

  it('accepts a custom colour only in the #RRGGBB form', async () => {
    const { wrapper, open } = popover();
    await open();
    const field = wrapper.get<HTMLInputElement>('input');
    expect(field.element.value).toBe(PALETTE.gold);
    for (const invalid of ['#12345', '#12345G', 'red', '']) {
      await field.setValue(invalid);
      await field.trigger('keydown', { key: 'Enter' });
      expect(field.attributes('aria-invalid'), invalid).toBe('true');
      expect(wrapper.text()).toContain('Use the format #RRGGBB');
    }
    expect(wrapper.emitted('color')).toBeUndefined();
    await field.setValue('#12aBcD');
    await wrapper.setProps({ color: '#12aBcD' });
    await field.trigger('keydown', { key: 'Enter' });
    expect(wrapper.emitted('color')).toEqual([['#12aBcD']]);
    expect(field.attributes('aria-invalid')).toBe('false');
  });

  it('closes on a press outside', async () => {
    const { wrapper, trigger, open } = popover();
    await open();
    wrapper.get('input').element.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    await wrapper.vm.$nextTick();
    expect(trigger.attributes('aria-expanded')).toBe('true');
    document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    await wrapper.vm.$nextTick();
    expect(trigger.attributes('aria-expanded')).toBe('false');
  });
});
