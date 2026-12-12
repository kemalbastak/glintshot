import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { emit } from '@tauri-apps/api/event';
import { mount } from '@vue/test-utils';
import Konva from 'konva';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n } from '../../../src/i18n';
import OverlayApp from '../../../src/windows/overlay/OverlayApp.vue';
import { connectOverlayEvents } from '../../../src/windows/overlay/session';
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

async function overlay() {
  const { session, bridge } = makeSession();
  await session.begin(beginEvent());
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
    const { wrapper, pointer, select } = await overlay();
    expect(wrapper.find('[role="toolbar"]').exists()).toBe(false);
    await pointer('pointerdown', 10, 10);
    await pointer('pointermove', 60, 40);
    expect(HTMLElement.prototype.setPointerCapture).toHaveBeenCalledWith(7);
    expect(wrapper.find('.loupe').exists()).toBe(true);
    expect(wrapper.get('.size-label').text()).toBe('100 × 60 px');
    expect(wrapper.find('[role="toolbar"]').exists()).toBe(false);
    await pointer('pointerup', 60, 40);
    expect(wrapper.find('.loupe').exists()).toBe(false);
    expect(wrapper.find('[role="toolbar"]').exists()).toBe(true);
    expect(wrapper.get('[data-segment] b').text()).toBe('Enter');
    await select();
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

  it('drives the session from the three capture events', async () => {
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
    await emit('capture:end', { captureId: 8, reason: 'cancelled' });
    expect(session.view.capture).toBeNull();
    stop();
  });
});
