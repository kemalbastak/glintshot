import { clearMocks, mockIPC, mockWindows } from '@tauri-apps/api/mocks';
import { emit } from '@tauri-apps/api/event';
import { mount } from '@vue/test-utils';
import Konva from 'konva';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n } from '../../../src/i18n';
import { GlintError } from '../../../src/ipc/errors';
import OverlayApp from '../../../src/windows/overlay/OverlayApp.vue';
import Loupe from '../../../src/windows/overlay/components/Loupe.vue';
import { connectOverlayEvents } from '../../../src/windows/overlay/session';
import { accessibleName } from '../../setup/a11y';
import { installKonvaStub, stubCanvas } from '../../setup/konva-stub';
import { beginEvent, makeSession, stubFrames } from '../../setup/overlay';

let restoreKonva: () => void;

beforeAll(() => {
  restoreKonva = installKonvaStub();
});

afterAll(() => {
  restoreKonva();
});

beforeEach(() => {
  mockWindows('overlay-1');
  mockIPC(() => undefined, { shouldMockEvents: true });
  stubFrames();
  const context = stubCanvas().getContext('2d');
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(context as never);
  HTMLElement.prototype.setPointerCapture = vi.fn();
});

afterEach(() => {
  for (const stage of [...Konva.stages]) stage.destroy();
  document.body.replaceChildren();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  clearMocks();
});

async function overlay(event = beginEvent()) {
  const { session, bridge } = makeSession();
  await session.begin(event);
  const wrapper = mount(OverlayApp, {
    props: { session },
    global: { plugins: [createAppI18n('en')] },
    attachTo: document.body,
  });
  const pointer = (type: string, clientX: number, clientY: number, over: object = {}) =>
    wrapper.get('.stage').trigger(type, { clientX, clientY, button: 0, pointerId: 7, ...over });
  const select = async () => {
    await pointer('pointerdown', 10, 10);
    await pointer('pointermove', 60, 40);
    await pointer('pointerup', 60, 40);
  };
  return { session, bridge, wrapper, pointer, select };
}

describe('OverlayApp', () => {
  it('shows the loupe while dragging and the toolbar once selected', async () => {
    const { wrapper, pointer } = await overlay();
    expect(wrapper.find('[role="toolbar"]').exists()).toBe(false);
    await pointer('pointerdown', 10, 10);
    await pointer('pointermove', 60, 40);
    expect(HTMLElement.prototype.setPointerCapture).toHaveBeenCalledWith(7);
    expect(wrapper.get('.loupe__coords').text()).toBe('120, 80');
    expect(wrapper.findComponent(Loupe).props('scale')).toBe(2);
    const { left, top, width, height } = wrapper.get<HTMLElement>('.outline').element.style;
    expect([left, top, width, height]).toEqual(['10px', '10px', '50px', '30px']);
    expect(wrapper.get('.size-label').text()).toBe('100 × 60 px');
    expect(wrapper.find('[role="toolbar"]').exists()).toBe(false);
    await pointer('pointerup', 60, 40);
    expect(wrapper.find('.loupe').exists()).toBe(false);
    expect(wrapper.find('[role="toolbar"]').exists()).toBe(true);
    expect(wrapper.get('[data-segment] b').text()).toBe('Enter');
  });

  it('highlights, selects and leaves windows in an area capture', async () => {
    const windows = [{ id: 9, x: 20, y: 10, width: 60, height: 40 }];
    const { session, wrapper, pointer } = await overlay(beginEvent({ windows }));
    const hintKeys = () => wrapper.findAll('[data-segment] b').map((key) => key.text());
    const outline = () => {
      const { left, top, width, height } = wrapper.get<HTMLElement>('.outline').element.style;
      return [left, top, width, height];
    };
    const windowBox = ['10px', '5px', '30px', '20px'];
    await pointer('pointermove', 20, 10);
    expect(hintKeys()).toEqual(['Click', 'Drag', 'Shift', 'Arrows', 'Esc']);
    expect(outline()).toEqual(windowBox);
    await pointer('pointerleave', 90, 10);
    expect(wrapper.find('.outline').exists()).toBe(false);
    await pointer('pointerdown', 20, 10);
    expect(outline()).toEqual(windowBox);
    expect(wrapper.find('.handle').exists()).toBe(false);
    expect(wrapper.find('.size-label').exists()).toBe(false);
    expect(wrapper.find('.loupe').exists()).toBe(false);
    await pointer('pointerup', 20, 10);
    expect(outline()).toEqual(windowBox);
    expect(wrapper.findAll('.handle')).toHaveLength(8);
    expect(wrapper.find('[role="toolbar"]').exists()).toBe(true);
    expect(session.view.selection.rect).toEqual({ x: 20, y: 10, width: 60, height: 40 });
  });

  it('connects every toolbar control to the session', async () => {
    const { session, bridge, wrapper, pointer, select } = await overlay();
    await select();
    const click = (name: string) => wrapper.get(`[aria-label="${name}"]`).trigger('click');
    await click('Rectangle');
    await click('Color and stroke');
    await click('Red');
    await wrapper.get('input[type="range"]').setValue('12');
    expect(session.view.snapshot).toMatchObject({
      tool: 'rect',
      style: { color: '#FF5A5F', stroke: 12 },
    });
    await pointer('pointerdown', 25, 20);
    await pointer('pointermove', 45, 30);
    await pointer('pointerup', 45, 30);
    expect(session.view.snapshot.shapeCount).toBe(1);
    await click('Undo');
    expect(session.view.snapshot.shapeCount).toBe(0);
    bridge.finish.mockRejectedValueOnce(new GlintError('too-large', 'error.too-large', {}));
    await wrapper.get('.done').trigger('click');
    await vi.waitFor(() => expect(wrapper.find('[role="alert"]').exists()).toBe(true));
    expect(bridge.finish.mock.calls[0]?.[0].action).toBe('done');
    await click('Cancel');
    expect(bridge.cancel).toHaveBeenCalledExactlyOnceWith(4);
  });

  it('the thickness slider shows and changes the selected shape', async () => {
    const { session, wrapper, pointer, select } = await overlay();
    await select();
    const click = (name: string) => wrapper.get(`[aria-label="${name}"]`).trigger('click');
    await click('Line');
    await pointer('pointerdown', 20, 20);
    await pointer('pointermove', 50, 20);
    await pointer('pointerup', 50, 20);
    await click('Color and stroke');
    const slider = () => wrapper.get<HTMLInputElement>('input[type="range"]');
    await slider().setValue('12');
    await click('Select');
    await pointer('pointerdown', 35, 20);
    await pointer('pointerup', 35, 20);
    if (!wrapper.find('input[type="range"]').exists()) await click('Color and stroke');
    expect(slider().element.value).toBe('4');
    slider().element.value = '20';
    await slider().trigger('input');
    expect(session.view.snapshot).toMatchObject({ selectedStroke: 4, style: { stroke: 12 } });
    await slider().trigger('change');
    expect(session.view.snapshot).toMatchObject({ selectedStroke: 20, style: { stroke: 20 } });
  });

  it('switches the style of the selected arrow and back', async () => {
    const { session, bridge, wrapper, pointer, select } = await overlay();
    await select();
    const click = (name: string) => wrapper.get(`[aria-label="${name}"]`).trigger('click');
    const pressed = () =>
      wrapper
        .findAll('[aria-label="Arrow style"] [aria-pressed="true"]')
        .map((button) => button.attributes('aria-label'));
    await click('Arrow');
    await pointer('pointerdown', 20, 20);
    await pointer('pointermove', 50, 20);
    await pointer('pointerup', 50, 20);
    await click('Select');
    expect(pressed()).toEqual([]);
    await pointer('pointerdown', 49, 20);
    await pointer('pointerup', 49, 20);
    expect(pressed()).toEqual(['Curved']);
    const remembered = bridge.rememberTool.mock.calls.length;
    for (const style of ['Straight', 'Double-headed', 'Curved']) {
      await click(style);
      expect(pressed()).toEqual([style]);
    }
    await click('Undo');
    expect(pressed()).toEqual(['Double-headed']);
    expect(session.view.snapshot.style.arrowStyle).toBe('curved');
    expect(bridge.rememberTool).toHaveBeenCalledTimes(remembered);
  });

  it('keeps the selection when the system cancels the pointer', async () => {
    const { session, pointer, select } = await overlay();
    await select();
    await pointer('pointerdown', 60, 40);
    await pointer('pointermove', 70, 50);
    await pointer('pointercancel', 70, 50);
    const rect = { x: 20, y: 20, width: 100, height: 60 };
    expect(session.view.selection).toMatchObject({ phase: 'selected', rect });
  });

  it('ignores secondary buttons and the native context menu', async () => {
    const { session, wrapper, pointer } = await overlay();
    await pointer('pointerdown', 10, 10, { button: 2 });
    expect(session.view.selection.phase).toBe('idle');
    const menu = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    wrapper.element.dispatchEvent(menu);
    expect(menu.defaultPrevented).toBe(true);
  });

  it('routes window keys to the session and stops after unmount', async () => {
    const { session, bridge, wrapper, select } = await overlay();
    await select();
    const press = (key: string, init: KeyboardEventInit = {}) => {
      const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init });
      document.body.dispatchEvent(event);
      return event;
    };
    expect(press('a', { metaKey: true }).defaultPrevented).toBe(true);
    expect(window.getSelection()?.toString() ?? '').toBe('');
    press('ArrowRight');
    expect(session.view.selection.rect?.x).toBe(22);
    wrapper.unmount();
    press('Escape');
    press('Escape');
    expect(bridge.cancel).not.toHaveBeenCalled();
  });

  it('keeps the keyboard focus when chrome is pressed, but not in a field', async () => {
    const { wrapper, select } = await overlay();
    await select();
    const pressed = (target: Element): boolean => {
      const event = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
      target.dispatchEvent(event);
      return event.defaultPrevented;
    };
    expect(pressed(wrapper.get('[aria-label="Arrow"]').element)).toBe(true);
    await wrapper.get('[aria-label="Color and stroke"]').trigger('click');
    expect(pressed(wrapper.get('input').element)).toBe(false);
    expect(pressed(wrapper.get('input[type="range"]').element)).toBe(false);
  });

  it('stops listening to the session after unmount', () => {
    const { session } = makeSession();
    const stop = vi.fn();
    vi.spyOn(session, 'subscribe').mockReturnValue(stop);
    const wrapper = mount(OverlayApp, {
      props: { session },
      global: { plugins: [createAppI18n('en')] },
    });
    expect(stop).not.toHaveBeenCalled();
    wrapper.unmount();
    expect(stop).toHaveBeenCalledTimes(1);
  });

  it('copies the text of the selection from the toolbar of a normal capture', async () => {
    const { bridge, wrapper, select } = await overlay();
    await select();
    await wrapper.get('[aria-label="Copy text"]').trigger('click');
    await vi.waitFor(() => expect(bridge.finish).toHaveBeenCalledTimes(1));
    const [meta, rgba] = bridge.finish.mock.calls[0] ?? [];
    expect(meta).toMatchObject({ action: 'ocr', width: 100, height: 60 });
    expect(rgba).toHaveLength(100 * 60 * 4);
  });

  it('offers only Cancel and Copy text in a text capture', async () => {
    const { bridge, wrapper, select } = await overlay(beginEvent({ intent: 'text' }));
    await select();
    const buttons = wrapper.findAll('button');
    expect(buttons.map((button) => accessibleName(button.element))).toEqual([
      'Cancel',
      'Copy text',
    ]);
    expect(wrapper.findAll('[data-segment]').map((segment) => segment.text())).toEqual([
      'Entercopy text',
      'Esccancel',
    ]);
    await buttons[0]?.trigger('click');
    expect(bridge.cancel).toHaveBeenCalledExactlyOnceWith(4);
  });

  it('shows what is being read on the page of the selection only', async () => {
    const here = await overlay(beginEvent({ intent: 'text' }));
    const monitor = { ...beginEvent().monitor, id: 2 };
    const elsewhere = await overlay(beginEvent({ intent: 'text', monitor }));
    await here.select();
    here.bridge.finish.mockReturnValue(new Promise(() => undefined));
    await here.wrapper.get('.copy-text').trigger('click');
    await vi.waitFor(() => expect(here.bridge.finish).toHaveBeenCalledTimes(1));
    for (const { session } of [here, elsewhere]) session.captureReading({ captureId: 4 });
    await here.wrapper.vm.$nextTick();
    const status = here.wrapper.get('[role="status"]');
    expect(status.text()).toContain('Reading text …');
    expect(elsewhere.wrapper.find('[role="status"]').exists()).toBe(false);
    for (const { wrapper } of [here, elsewhere]) {
      expect(wrapper.find('[role="toolbar"]').exists()).toBe(false);
      expect(wrapper.find('[data-segment]').exists()).toBe(false);
    }
    await status.get('button').trigger('click');
    expect(here.bridge.cancel).toHaveBeenCalledExactlyOnceWith(4);
  });

  it('drives the session from the four capture events', async () => {
    const { session, bridge } = makeSession();
    const stop = await connectOverlayEvents(session, 1);
    await emit('capture:begin', beginEvent({ captureId: 8 }));
    const elsewhere = beginEvent({ captureId: 8, monitor: { ...beginEvent().monitor, id: 2 } });
    await emit('capture:begin', elsewhere);
    await vi.waitFor(() => expect(bridge.painted).toHaveBeenCalledExactlyOnceWith(8, 1));
    session.pointerDown(new PointerEvent('pointerdown', { clientX: 1, clientY: 1 }));
    expect(session.view.selection.phase).toBe('creating');
    await emit('overlay:selection-claimed', { captureId: 8, monitorId: 2 });
    expect(session.view.selection.phase).toBe('idle');
    await emit('capture:reading', { captureId: 8 });
    expect(session.view.reading).toBe('elsewhere');
    await emit('capture:end', { captureId: 8, reason: 'cancelled' });
    expect(session.view.capture).toBeNull();
    stop();
  });
});
