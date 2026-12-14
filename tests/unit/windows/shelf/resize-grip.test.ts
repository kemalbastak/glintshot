import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';
import { createAppI18n } from '../../../../src/i18n';
import type { ShelfPosition } from '../../../../src/ipc/types';
import ResizeGrip from '../../../../src/windows/shelf/components/ResizeGrip.vue';

let wrapper: VueWrapper;

afterEach(() => wrapper.unmount());

function grip(position: ShelfPosition = 'bottom', value = 300): void {
  wrapper = mount(ResizeGrip, {
    props: { position, value, min: 220, max: 540.4 },
    global: { plugins: [createAppI18n('en')] },
    attachTo: document.body,
  });
}

const handle = () => wrapper.get('[role="separator"]');
const pointer = (type: string, screenX = 0, screenY = 0) =>
  handle().trigger(type, { button: 0, isPrimary: true, pointerId: 1, screenX, screenY });
const resized = () => wrapper.emitted('resize')?.map(([size]) => size) ?? [];
const committed = () => wrapper.emitted('commit')?.map(([size]) => size) ?? [];

describe('dragging the grip', () => {
  it.each<[ShelfPosition, number, number]>([
    ['bottom', 0, -40],
    ['top', 0, 40],
    ['left', 40, 0],
    ['right', -40, 0],
  ])('makes the %s shelf bigger toward the centre', async (position, x, y) => {
    grip(position);
    await pointer('pointerdown', 500, 500);
    await pointer('pointermove', 500 + x, 500 + y);
    expect(resized()).toEqual([340]);
    await pointer('pointermove', 500 - x, 500 - y);
    expect(resized()).toEqual([340, 260]);
  });

  it('stays between the limits', async () => {
    grip();
    await pointer('pointerdown', 0, 500);
    await pointer('pointermove', 0, 0);
    await pointer('pointermove', 0, 900);
    expect(resized()).toEqual([540.4, 220]);
  });

  it.each([
    [['pointerup', 'lostpointercapture']],
    [['pointercancel', 'lostpointercapture']],
    [['lostpointercapture']],
  ])('commits the last size once after %s', async (ends) => {
    grip();
    await pointer('pointerdown', 0, 500);
    await pointer('pointermove', 0, 490);
    await pointer('pointermove', 0, 450);
    for (const end of ends) await pointer(end);
    expect(committed()).toEqual([350]);
    await pointer('pointermove', 0, 400);
    expect(resized()).toEqual([310, 350]);
  });

  it('commits nothing for a press without a move', async () => {
    grip();
    await pointer('pointerdown', 0, 500);
    await pointer('pointerup', 0, 500);
    expect(committed()).toEqual([]);
  });
});

describe('the grip with the keyboard', () => {
  it.each<[ShelfPosition, string, string]>([
    ['bottom', 'ArrowUp', 'ArrowDown'],
    ['top', 'ArrowDown', 'ArrowUp'],
    ['left', 'ArrowRight', 'ArrowLeft'],
    ['right', 'ArrowLeft', 'ArrowRight'],
  ])('resizes the %s shelf with %s and %s', async (position, bigger, smaller) => {
    grip(position);
    await handle().trigger('keydown', { key: bigger });
    await handle().trigger('keydown', { key: bigger, shiftKey: true });
    await handle().trigger('keyup', { key: bigger });
    await handle().trigger('keydown', { key: smaller });
    await handle().trigger('blur');
    expect(resized()).toEqual([310, 360, 290]);
    expect(committed()).toEqual([360, 290]);
  });

  it('tells its name, its value and its limits', () => {
    grip('left', 379.6);
    expect(handle().attributes()).toMatchObject({
      'aria-label': 'Resize panel',
      'aria-orientation': 'vertical',
      'aria-valuenow': '380',
      'aria-valuemin': '220',
      'aria-valuemax': '540',
      tabindex: '0',
    });
  });
});
