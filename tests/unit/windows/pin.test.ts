import { clearMocks, mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n, type AppLocale } from '../../../src/i18n';
import type { ErrorCode, PinView } from '../../../src/ipc/types';
import PinApp from '../../../src/windows/pin/PinApp.vue';
import { routeTauriEvents } from '../../setup/tauri-events';

const view: PinView = {
  shotId: 7,
  logicalWidth: 400,
  logicalHeight: 200,
  scale: 1,
  minScale: 0.1,
  maxScale: 8,
  title: 'Pinned screenshot',
};

const failure = (code: ErrorCode) => ({ code, messageKey: `error.${code}`, params: {} });

const command = vi.fn<(name: string, args: Record<string, unknown>) => unknown>();
const callsTo = (name: string) =>
  command.mock.calls.filter(([called]) => called === name).map(([, args]) => args);
const reported = () => callsTo('report_frontend_error');

let wrapper: VueWrapper;

beforeEach(() => {
  command.mockReset().mockImplementation((name, args) => {
    if (name === 'pin_open') return view;
    return name === 'pin_zoom' ? { scale: args.scale } : null;
  });
  routeTauriEvents('pin-3', command);
  mockConvertFileSrc('macos');
  vi.stubGlobal('innerWidth', 400);
  vi.stubGlobal('innerHeight', 200);
});

afterEach(() => {
  wrapper.unmount();
  clearMocks();
  vi.unstubAllGlobals();
});

async function open(locale: AppLocale = 'en') {
  wrapper = mount(PinApp, {
    global: { plugins: [createAppI18n(locale)] },
    attachTo: document.body,
  });
  await flushPromises();
}

const image = () => wrapper.get('img');
const size = () => {
  const { width, height } = (image().element as HTMLImageElement).style;
  return [width, height];
};
const opacity = () => Number((image().element as HTMLImageElement).style.opacity);

async function send(type: string, init: Record<string, unknown> = {}): Promise<Event> {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.assign(event, { clientX: 100, clientY: 50, ...init });
  image().element.dispatchEvent(event);
  await flushPromises();
  return event;
}

const wheel = (deltaY: number, init: Record<string, unknown> = {}) =>
  send('wheel', { deltaX: 0, deltaY, deltaMode: 0, altKey: false, ctrlKey: false, ...init });

async function press(key: string, init: KeyboardEventInit = {}): Promise<KeyboardEvent> {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init });
  window.dispatchEvent(event);
  await flushPromises();
  return event;
}

function openAs(changes: Partial<PinView>) {
  command.mockImplementation((name, args) => {
    if (name === 'pin_open') return { ...view, ...changes };
    return name === 'pin_zoom' ? { scale: args.scale } : null;
  });
}

function answerZooms() {
  const answers: Array<(scale: number) => void> = [];
  const refusals: Array<(reason: unknown) => void> = [];
  command.mockImplementation((name) => {
    if (name !== 'pin_zoom') return name === 'pin_open' ? view : null;
    return new Promise((resolve, reject) => {
      answers.push((scale) => resolve({ scale }));
      refusals.push(reject);
    });
  });
  return { answers, refusals };
}

describe('pin image', () => {
  it.each<[AppLocale, string]>([
    ['en', 'Pinned screenshot'],
    ['tr', 'Sabitlenmiş ekran görüntüsü'],
  ])('shows the exported image of the shot with a name in %s', async (locale, name) => {
    await open(locale);
    expect(callsTo('pin_open')).toEqual([{}]);
    expect(image().attributes()).toMatchObject({
      src: 'glintshot://localhost/shot/7',
      alt: name,
      draggable: 'false',
    });
    expect(opacity()).toBe(1);
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
  });

  it.each([
    [{}, ['400px', '200px']],
    [{ logicalWidth: 100.5, logicalHeight: 50.5 }, ['100.5px', '50.5px']],
    [{ logicalWidth: 100.5, logicalHeight: 50.5, scale: 1.5 }, ['150.75px', '75.75px']],
  ])('gives the image its own size times the scale with %j', async (changes, expected) => {
    openAs(changes);
    await open();
    expect(size()).toEqual(expected);
  });

  it('says what is wrong when the pin cannot be opened, and can still be closed', async () => {
    command.mockImplementation((name) => {
      if (name === 'pin_open') throw failure('not-found');
      return null;
    });
    await open();
    expect(wrapper.get('[role="alert"]').text()).toBe('This item is no longer available.');
    expect(wrapper.find('img').exists()).toBe(false);
    expect(reported()).toEqual([{ code: 'not-found', where: 'pin' }]);
    await press('Escape');
    expect(callsTo('pin_action')).toEqual([{ action: 'close' }]);
  });

  it('says so when the image does not load', async () => {
    await open();
    await image().trigger('error');
    await flushPromises();
    expect(wrapper.get('[role="alert"]').text()).not.toBe('');
    expect(wrapper.find('img').exists()).toBe(false);
    expect(reported()).toEqual([{ code: 'internal', where: 'pin' }]);
  });

  it('keeps its image when the page goes away', async () => {
    await open();
    window.dispatchEvent(new Event('pagehide'));
    await flushPromises();
    expect(image().attributes('src')).toBe('glintshot://localhost/shot/7');
  });
});

describe('pin zoom', () => {
  it('scales about the pointer with the wheel', async () => {
    await open();
    expect((await wheel(-10)).defaultPrevented).toBe(true);
    await wheel(10, { clientX: 400, clientY: 0 });
    const [larger, smaller] = callsTo('pin_zoom');
    expect(larger).toEqual({ scale: Math.exp(0.1), anchorX: 0.25, anchorY: 0.25 });
    expect(smaller).toMatchObject({ anchorX: 1, anchorY: 0 });
    expect(smaller?.scale).toBeCloseTo(1, 10);
  });

  it('keeps the anchor inside the pin when the pointer already left it', async () => {
    await open();
    await wheel(-10, { clientX: 500, clientY: -20 });
    expect(callsTo('pin_zoom')[0]).toMatchObject({ anchorX: 1, anchorY: 0 });
  });

  it('asks for one scale at a time and then for the latest one only', async () => {
    const { answers } = answerZooms();
    await open();
    await wheel(-10);
    await wheel(-10, { clientX: 200 });
    await wheel(-10, { clientX: 300 });
    expect(callsTo('pin_zoom')).toHaveLength(1);
    answers[0]?.(Math.exp(0.1));
    await flushPromises();
    expect(callsTo('pin_zoom')).toHaveLength(2);
    expect(callsTo('pin_zoom')[1]?.scale).toBeCloseTo(Math.exp(0.3), 10);
    expect(callsTo('pin_zoom')[1]).toMatchObject({ anchorX: 0.75, anchorY: 0.25 });
    answers[1]?.(Math.exp(0.3));
    await flushPromises();
    expect(callsTo('pin_zoom')).toHaveLength(2);
  });

  it('goes on from the scale that Rust answered', async () => {
    const { answers } = answerZooms();
    await open();
    await wheel(-10);
    answers[0]?.(2);
    await flushPromises();
    await wheel(-10);
    expect(callsTo('pin_zoom')[1]?.scale).toBeCloseTo(2 * Math.exp(0.1), 10);
  });

  it.each([
    ['largest', -100, 8],
    ['smallest', 100, 0.1],
  ])('stops at the %s scale and asks no more', async (_name, deltaY, limit) => {
    await open();
    for (let turn = 0; turn < 20; turn += 1) await wheel(deltaY);
    const calls = callsTo('pin_zoom');
    expect(calls.at(-1)?.scale).toBe(limit);
    expect(calls.filter(({ scale }) => scale === limit)).toHaveLength(1);
  });

  it('stops at the limit of a thin pin', async () => {
    openAs({ logicalHeight: 20, minScale: 0.4 });
    await open();
    for (let turn = 0; turn < 20; turn += 1) await wheel(100);
    expect(callsTo('pin_zoom').at(-1)?.scale).toBe(0.4);
    expect(size()).toEqual(['160px', '8px']);
  });

  it('keeps the image on the window while it changes and then at the answered scale', async () => {
    const { answers, refusals } = answerZooms();
    await open();
    await wheel(-10);
    await wheel(-10);
    expect(size()).toEqual(['100%', '100%']);
    answers[0]?.(1.5);
    await flushPromises();
    expect(size()).toEqual(['100%', '100%']);
    answers[1]?.(2);
    await flushPromises();
    expect(size()).toEqual(['800px', '400px']);
    await wheel(-10);
    refusals[2]?.(failure('internal'));
    await flushPromises();
    expect(size()).toEqual(['800px', '400px']);
  });

  it('asks for nothing when the wheel turns sideways', async () => {
    await open();
    await wheel(0, { deltaX: 40 });
    expect(callsTo('pin_zoom')).toEqual([]);
  });

  it('reports a refused scale, drops the waiting one and goes on from the last good one', async () => {
    const { refusals } = answerZooms();
    await open();
    await wheel(-10);
    await wheel(-10);
    refusals[0]?.(failure('not-found'));
    await flushPromises();
    expect(reported()).toEqual([{ code: 'not-found', where: 'pin' }]);
    expect(callsTo('pin_zoom')).toHaveLength(1);
    await wheel(-10);
    expect(callsTo('pin_zoom')[1]?.scale).toBeCloseTo(Math.exp(0.1), 10);
  });

  it('follows a pinch and ignores the wheel events that come with it', async () => {
    await open();
    expect((await send('gesturestart', { scale: 1 })).defaultPrevented).toBe(true);
    await send('gesturechange', { scale: 2 });
    await wheel(-10, { ctrlKey: true });
    await send('gesturechange', { scale: 3 });
    expect(callsTo('pin_zoom')).toEqual([
      { scale: 2, anchorX: 0.25, anchorY: 0.25 },
      { scale: 3, anchorX: 0.25, anchorY: 0.25 },
    ]);
    await send('gestureend', { scale: 3 });
    await wheel(-10, { ctrlKey: true });
    expect(callsTo('pin_zoom')).toHaveLength(3);
  });
});

describe('pin opacity', () => {
  it('changes in steps of 5 % between 10 % and 100 %, without a command', async () => {
    await open();
    const turn = (deltaY: number) => wheel(deltaY, { altKey: true });
    const before = command.mock.calls.length;
    expect((await turn(-100)).defaultPrevented).toBe(true);
    expect(opacity()).toBe(1);
    await turn(100);
    expect(opacity()).toBe(0.95);
    await turn(100);
    expect(opacity()).toBe(0.9);
    await turn(-100);
    expect(opacity()).toBe(0.95);
    for (let i = 0; i < 25; i += 1) await turn(100);
    expect(opacity()).toBe(0.1);
    await turn(-100);
    expect(opacity()).toBe(0.15);
    expect(command.mock.calls).toHaveLength(before);
  });

  it('collects the small moves of a trackpad into whole steps', async () => {
    await open();
    const shown: number[] = [];
    for (let move = 0; move < 8; move += 1) {
      await wheel(4, { altKey: true });
      shown.push(opacity());
    }
    expect(shown).toEqual([1, 1, 1, 0.95, 0.95, 0.95, 0.95, 0.9]);
  });
});

describe('pin drag', () => {
  const move = (clientX: number, clientY: number, buttons = 1) =>
    send('pointermove', { clientX, clientY, buttons });

  it('starts one window drag after more than 3 px', async () => {
    await open();
    await send('pointerdown', { button: 0 });
    await move(103, 50);
    expect(callsTo('pin_drag_start')).toEqual([]);
    await move(103, 51);
    await move(130, 60);
    expect(callsTo('pin_drag_start')).toEqual([{}]);
  });

  it.each([
    ['another button', { button: 2 }, null, 2],
    ['a released button', { button: 0 }, 'pointerup', 1],
    ['a cancelled pointer', { button: 0 }, 'pointercancel', 1],
    ['a release outside the window', { button: 0 }, null, 0],
  ])('does not drag with %s', async (_name, down, then, buttons) => {
    await open();
    await send('pointerdown', down);
    if (then) await send(then);
    await move(160, 90, buttons);
    await move(170, 90);
    expect(callsTo('pin_drag_start')).toEqual([]);
  });

  it('reports a drag that the system refused and can drag again', async () => {
    await open();
    command.mockImplementationOnce(() => {
      throw failure('internal');
    });
    for (let drag = 0; drag < 2; drag += 1) {
      await send('pointerdown', { button: 0 });
      await move(120, 50);
    }
    expect(callsTo('pin_drag_start')).toHaveLength(2);
    expect(reported()).toEqual([{ code: 'internal', where: 'pin' }]);
  });
});

describe('pin commands', () => {
  it('opens the native menu in place of the one of the web view', async () => {
    await open();
    expect((await send('contextmenu')).defaultPrevented).toBe(true);
    expect(callsTo('pin_menu')).toEqual([{}]);
    expect(callsTo('pin_action')).toEqual([]);
  });

  it('opens the editor with a double click', async () => {
    await open();
    await send('dblclick');
    expect(callsTo('pin_action')).toEqual([{ action: 'edit' }]);
    expect(wrapper.find('img').exists()).toBe(true);
  });

  it.each<[string, KeyboardEventInit]>([
    ['Escape', {}],
    ['w', { code: 'KeyW', metaKey: true }],
    ['w', { code: 'KeyW', ctrlKey: true }],
    ['W', { code: 'KeyW', ctrlKey: true }],
  ])('closes with %s %j', async (key, init) => {
    await open();
    expect((await press(key, init)).defaultPrevented).toBe(true);
    expect(callsTo('pin_action')).toEqual([{ action: 'close' }]);
  });

  it.each<[string, KeyboardEventInit]>([
    ['w', { code: 'KeyW' }],
    ['w', { code: 'KeyW', metaKey: true, altKey: true }],
    ['W', { code: 'KeyW', metaKey: true, shiftKey: true }],
    ['w', { code: 'KeyW', metaKey: true, ctrlKey: true }],
    ['q', { code: 'KeyQ', metaKey: true }],
    ['Enter', {}],
  ])('leaves %s %j alone', async (key, init) => {
    await open();
    expect((await press(key, init)).defaultPrevented).toBe(false);
    expect(callsTo('pin_action')).toEqual([]);
  });

  it('asks once while the same action runs and again after it failed', async () => {
    await open();
    let refuse: (reason: unknown) => void = () => undefined;
    command.mockImplementationOnce(() => new Promise((_, reject) => (refuse = reject)));
    await press('Escape');
    expect((await press('Escape', { repeat: true })).defaultPrevented).toBe(true);
    expect(callsTo('pin_action')).toHaveLength(1);
    refuse(failure('internal'));
    await flushPromises();
    expect(reported()).toEqual([{ code: 'internal', where: 'pin' }]);
    await press('Escape');
    expect(callsTo('pin_action')).toHaveLength(2);
  });

  it('stops listening when it is gone', async () => {
    await open();
    wrapper.unmount();
    await press('Escape');
    expect(callsTo('pin_action')).toEqual([]);
  });
});
