import { clearMocks, mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n } from '../../../src/i18n';
import type { ErrorCode, QuickCardView, ToastView } from '../../../src/ipc/types';
import QuickCardApp from '../../../src/windows/quick-card/QuickCardApp.vue';
import { missingAccessibleNames } from '../../setup/a11y';
import { routeTauriEvents } from '../../setup/tauri-events';

const copied: QuickCardView = {
  shotId: 12,
  width: 1120,
  height: 680,
  status: { kind: 'copied' },
};
const saveFailed: ToastView = {
  id: 7,
  key: 'toast.saveFailed',
  params: { folder: 'Screenshots' },
  action: { id: 'chooseFolder', labelKey: 'toast.action.chooseFolder' },
};
const pressPaste: ToastView = {
  id: 9,
  key: 'toast.copiedPressPaste',
  params: { key: '⌘V' },
  action: { id: 'openAccessibility', labelKey: 'toast.action.openAccessibility' },
};
const captureFailed: ToastView = { id: 8, key: 'toast.captureFailed', params: {}, action: null };

const failure = (code: ErrorCode) => ({ code, messageKey: `error.${code}`, params: {} });

const command = vi.fn<(name: string, args: Record<string, unknown>) => unknown>();
const callsTo = (name: string) =>
  command.mock.calls.filter(([called]) => called === name).map(([, args]) => args);

let wrapper: VueWrapper;
let events: ReturnType<typeof routeTauriEvents>;
let contentHeight: number;
let notifyResize: () => void;

beforeEach(async () => {
  vi.useFakeTimers();
  contentHeight = 290;
  command.mockReset().mockReturnValue(null);
  events = routeTauriEvents('quick-card', command);
  mockConvertFileSrc('macos');
  vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockReturnValue(380);
  vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockImplementation(() => contentHeight);
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(callback: () => void) {
        notifyResize = callback;
      }
      observe() {}
      disconnect() {}
    },
  );
  wrapper = mount(QuickCardApp, {
    global: { plugins: [createAppI18n('en')] },
    attachTo: document.body,
  });
  await flushPromises();
});

afterEach(() => {
  wrapper.unmount();
  clearMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

async function send(
  event: 'quick-card:show' | 'quick-card:hide' | 'toast:show' | 'toast:hide',
  payload: unknown,
) {
  events.emitTo('quick-card', event, payload);
  await flushPromises();
}

const button = (name: string) => {
  const found = wrapper
    .findAll('button')
    .find((b) => b.text() === name || b.attributes('aria-label') === name);
  if (!found) throw new Error(`no button named ${name}`);
  return found;
};

async function press(name: string) {
  await button(name).trigger('click');
  await flushPromises();
}

describe('quick card', () => {
  it.each<[string, QuickCardView['status'], string]>([
    ['copied', { kind: 'copied' }, 'Copied to clipboard'],
    ['saved', { kind: 'saved', fileName: 'Shot {1}.png' }, 'Saved: Shot {1}.png'],
    ['plain', { kind: 'plain' }, ''],
  ])('status-variants: %s', async (_kind, status, text) => {
    await send('quick-card:show', { ...copied, status });
    expect(wrapper.get('[data-test="status"]').text()).toBe(text);
    expect(wrapper.get('[data-test="dimensions"]').text()).toBe('1120 × 680');
  });

  it('offers Edit, Save, Copy and Pin, all enabled', async () => {
    await send('quick-card:show', copied);
    const actions = wrapper.findAll('.card__actions button');
    expect(actions.map((action) => action.text())).toEqual(['Edit', 'Save', 'Copy', 'Pin']);
    for (const action of actions) {
      const { disabled, 'aria-disabled': ariaDisabled, title } = action.attributes();
      expect([disabled, ariaDisabled, title], action.text()).toEqual([
        undefined,
        undefined,
        undefined,
      ]);
    }
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
  });

  it.each([
    ['Edit', 'edit'],
    ['Pin', 'pin'],
  ])('%s opens its window and leaves the card', async (name, action) => {
    await send('quick-card:show', copied);
    await press(name);
    expect(callsTo('quick_card_action')).toEqual([{ shotId: 12, action }]);
    expect(wrapper.find('[data-test="card"]').exists()).toBe(false);
  });

  it('keeps the card with an error line when the pin window cannot open', async () => {
    await send('quick-card:show', copied);
    command.mockImplementationOnce(() => {
      throw failure('internal');
    });
    await press('Pin');
    expect(wrapper.get('[data-test="status"]').text()).toBe('Copied to clipboard');
    expect(wrapper.get('[role="alert"]').text()).not.toBe('');
  });

  it('thumb-uses-shot-url', async () => {
    await send('quick-card:show', copied);
    expect(wrapper.get('img').attributes('src')).toBe('glintshot://localhost/shot/12/thumb');
  });

  it('releases the thumbnail of a replaced and of a hidden card', async () => {
    await send('quick-card:show', copied);
    const replaced = wrapper.get('img').element;
    await send('quick-card:show', { ...copied, shotId: 13 });
    const hidden = wrapper.get('img').element;
    expect(replaced.hasAttribute('src')).toBe(false);
    expect(hidden.getAttribute('src')).toBe('glintshot://localhost/shot/13/thumb');
    await send('quick-card:hide', { shotId: 13 });
    expect(hidden.hasAttribute('src')).toBe(false);
  });

  it('hover-calls-command', async () => {
    await send('quick-card:show', copied);
    const card = wrapper.get('[data-test="card"]');
    await card.trigger('mouseenter');
    await card.trigger('mouseleave');
    expect(callsTo('quick_card_hover')).toEqual([
      { shotId: 12, hovering: true },
      { shotId: 12, hovering: false },
    ]);
  });

  it('pauses the next card when it appears under the pointer, but not after a hide', async () => {
    await send('quick-card:show', copied);
    await wrapper.get('[data-test="card"]').trigger('mouseenter');
    await send('quick-card:show', { ...copied, shotId: 13 });
    expect(callsTo('quick_card_hover').at(-1)).toEqual({ shotId: 13, hovering: true });
    await send('quick-card:hide', { shotId: 13 });
    await send('quick-card:show', { ...copied, shotId: 14 });
    expect(callsTo('quick_card_hover')).toHaveLength(2);
  });

  it('never moves the keyboard focus', async () => {
    const focus = vi.spyOn(HTMLElement.prototype, 'focus');
    await send('quick-card:show', copied);
    await send('toast:show', saveFailed);
    expect(focus).not.toHaveBeenCalled();
    expect(wrapper.find('[autofocus]').exists()).toBe(false);
  });
});

describe('quick card actions', () => {
  it('shows the status returned by Save', async () => {
    await send('quick-card:show', copied);
    command.mockReturnValueOnce({ ...copied, status: { kind: 'saved', fileName: 'Shot.png' } });
    await press('Save');
    expect(callsTo('quick_card_action')).toEqual([{ shotId: 12, action: 'save' }]);
    expect(wrapper.get('[data-test="status"]').text()).toBe('Saved: Shot.png');
  });

  it.each<[string, ErrorCode]>([
    ['Copy', 'clipboard-failed'],
    ['Copy', 'clipboard-busy'],
    ['Save', 'save-failed'],
    ['Edit', 'limit-reached'],
    ['Pin', 'limit-reached'],
  ])('keeps the status when %s fails, because Rust shows the toast', async (name, code) => {
    await send('quick-card:show', copied);
    command.mockImplementationOnce(() => {
      throw failure(code);
    });
    await press(name);
    expect(wrapper.get('[data-test="status"]').text()).toBe('Copied to clipboard');
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
    expect(callsTo('report_frontend_error')).toEqual([{ code, where: 'quick-card' }]);
  });

  it('shows an error that Rust did not toast and clears it with the next card', async () => {
    await send('quick-card:show', copied);
    command.mockImplementationOnce(() => {
      throw failure('not-found');
    });
    await press('Save');
    expect(wrapper.get('[role="alert"]').text()).toBe('This item is no longer available.');
    await send('quick-card:show', { ...copied, shotId: 13 });
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
  });

  it('ignores a repeated click while the action runs and a result for a replaced card', async () => {
    let finish: (view: QuickCardView) => void = () => undefined;
    await send('quick-card:show', copied);
    command.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
    await press('Save');
    await press('Save');
    expect(callsTo('quick_card_action')).toHaveLength(1);
    await send('quick-card:show', { ...copied, shotId: 13 });
    finish({ ...copied, status: { kind: 'saved', fileName: 'old.png' } });
    await flushPromises();
    expect(wrapper.get('[data-test="status"]').text()).toBe('Copied to clipboard');
  });

  it('closes a card whose capture is already gone', async () => {
    await send('quick-card:show', copied);
    command.mockImplementationOnce(() => {
      throw failure('not-found');
    });
    await press('Close');
    expect(callsTo('quick_card_action')).toEqual([{ shotId: 12, action: 'close' }]);
    expect(wrapper.find('[data-test="card"]').exists()).toBe(false);
    await vi.advanceTimersByTimeAsync(200);
    expect(callsTo('quick_card_hide')).toHaveLength(1);
    expect(callsTo('quick_card_layout')).toHaveLength(1);
  });
});

describe('quick card drag', () => {
  const pointer = async (
    type: 'pointermove' | 'pointerup' | 'pointercancel',
    init: MouseEventInit = {},
  ) => {
    window.dispatchEvent(new MouseEvent(type, init));
    await flushPromises();
  };
  const press = (button = 0) =>
    wrapper.get('img').trigger('pointerdown', { button, clientX: 100, clientY: 50 });
  const move = (clientX: number, clientY: number, buttons = 1) =>
    pointer('pointermove', { clientX, clientY, buttons });
  const drags = () => callsTo('quick_card_drag');

  it('starts one drag at the pressed point after 4 px and lets the page keep its image', async () => {
    await send('quick-card:show', copied);
    expect(wrapper.get('img').attributes('draggable')).toBe('false');
    await press();
    await move(103, 52);
    expect(drags()).toEqual([]);
    await move(96, 50);
    expect(drags()).toEqual([{ shotId: 12, x: 100, y: 50 }]);
    await move(60, 50);
    expect(drags()).toHaveLength(1);
  });

  it('starts only from the thumbnail', async () => {
    await send('quick-card:show', copied);
    await move(160, 90);
    await wrapper.get('[data-test="status"]').trigger('pointerdown', { button: 0 });
    await move(160, 90);
    expect(drags()).toEqual([]);
  });

  it.each([
    ['another button', 2, null, 3],
    ['a released button', 0, 'pointerup', 1],
    ['a cancelled pointer', 0, 'pointercancel', 1],
    ['a release outside the window', 0, null, 0],
  ] as const)('does not start with %s', async (_name, button, then, buttons) => {
    await send('quick-card:show', copied);
    await press(button);
    if (then) await pointer(then);
    await move(160, 90, buttons);
    await move(170, 90);
    expect(drags()).toEqual([]);
  });

  it('forgets the press when another card takes the place', async () => {
    await send('quick-card:show', copied);
    await press();
    await send('quick-card:show', { ...copied, shotId: 13 });
    await move(160, 90);
    expect(drags()).toEqual([]);
    await press();
    await move(160, 90);
    expect(drags()).toEqual([{ shotId: 13, x: 100, y: 50 }]);
  });

  it('stops listening to the pointer with the card', async () => {
    const added = vi.spyOn(window, 'addEventListener');
    const removed = vi.spyOn(window, 'removeEventListener');
    const ofPointer = (spy: typeof added | typeof removed) =>
      spy.mock.calls.filter(([type]) => type.startsWith('pointer'));
    await send('quick-card:show', copied);
    expect(ofPointer(added)).toHaveLength(3);
    await press();
    await send('quick-card:hide', { shotId: 12 });
    expect(ofPointer(removed)).toEqual(ofPointer(added));
    await move(160, 90);
    expect(drags()).toEqual([]);
  });

  it.each<[ErrorCode, string]>([
    ['drag-failed', "Couldn't start the drag. Please try again."],
    ['not-found', 'This item is no longer available.'],
  ])('shows %s in the card and clears it with a drag that starts', async (code, text) => {
    await send('quick-card:show', copied);
    command.mockImplementationOnce(() => {
      throw failure(code);
    });
    await press();
    await move(160, 90);
    expect(wrapper.get('[role="alert"]').text()).toBe(text);
    expect(callsTo('report_frontend_error')).toEqual([{ code, where: 'quick-card' }]);
    await press();
    await move(160, 90);
    expect(drags()).toHaveLength(2);
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
  });

  it('stops counting as hovered with a drag until the pointer moves on the card again', async () => {
    await send('quick-card:show', copied);
    const hovers = () => callsTo('quick_card_hover').map(({ hovering }) => hovering);
    const card = wrapper.get('[data-test="card"]');
    await card.trigger('mouseenter');
    await card.trigger('mousemove');
    expect(hovers()).toEqual([true]);
    await press();
    await move(160, 90);
    expect(hovers()).toEqual([true, false]);
    await card.trigger('mousemove');
    await card.trigger('mousemove');
    expect(hovers()).toEqual([true, false, true]);
  });

  it('stays hovered when the drag does not start', async () => {
    await send('quick-card:show', copied);
    await wrapper.get('[data-test="card"]').trigger('mouseenter');
    command.mockImplementationOnce(() => {
      throw failure('drag-failed');
    });
    await press();
    await move(160, 90);
    expect(drags()).toHaveLength(1);
    expect(callsTo('quick_card_hover')).toEqual([{ shotId: 12, hovering: true }]);
  });

  it('leaves the hover of the next card alone when an older drag starts late', async () => {
    let start: (result: null) => void = () => undefined;
    await send('quick-card:show', copied);
    await wrapper.get('[data-test="card"]').trigger('mouseenter');
    command.mockReturnValueOnce(new Promise((resolve) => (start = resolve)));
    await press();
    await move(160, 90);
    await send('quick-card:show', { ...copied, shotId: 13 });
    start(null);
    await flushPromises();
    expect(callsTo('quick_card_hover')).toEqual([
      { shotId: 12, hovering: true },
      { shotId: 13, hovering: true },
    ]);
  });

  it('asks once while a drag starts and keeps its failure away from the next card', async () => {
    let fail: (error: unknown) => void = () => undefined;
    await send('quick-card:show', copied);
    command.mockReturnValueOnce(new Promise((_resolve, reject) => (fail = reject)));
    for (let drag = 0; drag < 2; drag += 1) {
      await press();
      await move(160, 90);
    }
    expect(drags()).toHaveLength(1);
    await send('quick-card:show', { ...copied, shotId: 13 });
    fail(failure('drag-failed'));
    await flushPromises();
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
  });

  it('keeps the error of the next card when an older drag starts late', async () => {
    let start: (result: null) => void = () => undefined;
    await send('quick-card:show', copied);
    command.mockReturnValueOnce(new Promise((resolve) => (start = resolve)));
    await press();
    await move(160, 90);
    await send('quick-card:show', { ...copied, shotId: 13 });
    command.mockImplementationOnce(() => {
      throw failure('drag-failed');
    });
    await press();
    await move(160, 90);
    start(null);
    await flushPromises();
    expect(wrapper.find('[role="alert"]').exists()).toBe(true);
  });
});

describe('quick card page start', () => {
  const names = ['quick-card:show', 'quick-card:hide', 'toast:show', 'toast:hide'] as const;

  it('announces itself once, after it listens to every event', async () => {
    wrapper.unmount();
    let listening: boolean[] = [];
    command.mockReset().mockImplementation((name) => {
      if (name === 'quick_card_ready') listening = names.map((event) => events.listening(event));
      return null;
    });
    let acceptListeners = (): void => undefined;
    const hostReady = new Promise<void>((resolve) => (acceptListeners = resolve));
    events = routeTauriEvents('quick-card', command, hostReady);
    wrapper = mount(QuickCardApp, { global: { plugins: [createAppI18n('en')] } });
    await flushPromises();
    expect(callsTo('quick_card_ready')).toEqual([]);
    acceptListeners();
    await flushPromises();
    expect(callsTo('quick_card_ready')).toHaveLength(1);
    expect(listening).toEqual([true, true, true, true]);
  });
});

describe('quick card window layout', () => {
  it('asks for no layout before something is shown', async () => {
    notifyResize();
    await vi.advanceTimersByTimeAsync(200);
    expect(callsTo('quick_card_layout')).toEqual([]);
  });

  it('reports the size of a new card without waiting for an animation frame', async () => {
    vi.stubGlobal('requestAnimationFrame', () => 0);
    await send('quick-card:show', copied);
    expect(callsTo('quick_card_layout')).toEqual([{ width: 380, height: 290 }]);
  });

  it('brings a second card to the front even when its size is unchanged', async () => {
    await send('quick-card:show', copied);
    await vi.advanceTimersByTimeAsync(200);
    await send('quick-card:show', { ...copied, shotId: 13 });
    expect(callsTo('quick_card_layout')).toHaveLength(2);
  });

  it('reports at most once per frame and only the latest size', async () => {
    await send('quick-card:show', copied);
    for (const height of [300, 310, 320]) {
      contentHeight = height;
      notifyResize();
    }
    expect(callsTo('quick_card_layout')).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(200);
    notifyResize();
    expect(callsTo('quick_card_layout').slice(1)).toEqual([{ width: 380, height: 320 }]);
  });

  it('never asks for more than the height the command accepts', async () => {
    contentHeight = 801;
    await send('quick-card:show', copied);
    expect(callsTo('quick_card_layout')).toEqual([{ width: 380, height: 800 }]);
  });

  it('hides the window when the card goes and no toast remains', async () => {
    await send('quick-card:show', copied);
    notifyResize();
    await send('quick-card:hide', { shotId: 12 });
    notifyResize();
    await vi.advanceTimersByTimeAsync(200);
    expect(callsTo('quick_card_layout')).toHaveLength(1);
    expect(callsTo('quick_card_hide')).toHaveLength(1);
    expect(wrapper.find('[data-test="card"]').exists()).toBe(false);
  });

  it('brings the remaining toast back after Rust hid the window with the card', async () => {
    await send('quick-card:show', copied);
    await send('toast:show', captureFailed);
    await vi.advanceTimersByTimeAsync(200);
    const before = callsTo('quick_card_layout').length;
    contentHeight = 54;
    await send('quick-card:hide', { shotId: 12 });
    expect(callsTo('quick_card_layout').slice(before)).toEqual([{ width: 380, height: 54 }]);
    expect(callsTo('quick_card_hide')).toEqual([]);
  });

  it('hides the window when the last toast goes and shows it again for the next one', async () => {
    await send('toast:show', captureFailed);
    await vi.advanceTimersByTimeAsync(200);
    await send('toast:hide', { id: 8 });
    expect(callsTo('quick_card_hide')).toHaveLength(1);
    expect(callsTo('quick_card_layout')).toHaveLength(1);
    await send('toast:show', { ...captureFailed, id: 9 });
    expect(callsTo('quick_card_layout')).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(200);
    expect(callsTo('quick_card_layout')).toHaveLength(2);
    expect(callsTo('quick_card_hide')).toHaveLength(1);
  });
});

describe('toasts', () => {
  const toastText = () => wrapper.findAll('[data-test="toast"]').map((toast) => toast.text());

  it.each<[string, ToastView, number]>([
    ['8 s', captureFailed, 8_000],
    ['15 s with an action', saveFailed, 15_000],
  ])('dismisses after %s', async (_name, toast, ms) => {
    await send('toast:show', toast);
    await vi.advanceTimersByTimeAsync(ms - 1);
    expect(callsTo('toast_dismiss')).toEqual([]);
    await vi.advanceTimersByTimeAsync(1);
    expect(callsTo('toast_dismiss')).toEqual([{ toastId: toast.id }]);
    expect(toastText()).toEqual([]);
  });

  it('pauses while hovered and continues with the remaining time', async () => {
    await send('toast:show', captureFailed);
    await vi.advanceTimersByTimeAsync(7_000);
    await wrapper.get('[data-test="toast"]').trigger('mouseenter');
    await vi.advanceTimersByTimeAsync(60_000);
    expect(callsTo('toast_dismiss')).toEqual([]);
    await wrapper.get('[data-test="toast"]').trigger('mouseleave');
    await vi.advanceTimersByTimeAsync(999);
    expect(callsTo('toast_dismiss')).toEqual([]);
    await vi.advanceTimersByTimeAsync(1);
    expect(callsTo('toast_dismiss')).toEqual([{ toastId: 8 }]);
  });

  it('removes only the toast Rust closes and stops its timer', async () => {
    await send('toast:show', saveFailed);
    await send('toast:show', captureFailed);
    await send('toast:hide', { id: 7 });
    expect(toastText()).toEqual(["Couldn't capture the screen"]);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(callsTo('toast_dismiss')).toEqual([{ toastId: 8 }]);
  });

  it('dismisses on request', async () => {
    await send('toast:show', captureFailed);
    await press('Dismiss');
    expect(callsTo('toast_dismiss')).toEqual([{ toastId: 8 }]);
    expect(toastText()).toEqual([]);
  });

  it('keeps the toast when the folder dialog is cancelled and opens one dialog at a time', async () => {
    let close: (result: unknown) => void = () => undefined;
    await send('toast:show', saveFailed);
    command.mockReturnValueOnce(new Promise((resolve) => (close = resolve)));
    await press('Choose folder…');
    await press('Choose folder…');
    expect(callsTo('toast_action')).toEqual([{ toastId: 7, action: 'chooseFolder' }]);
    close({ kind: 'cancelled' });
    await flushPromises();
    expect(toastText()).toHaveLength(1);
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
  });

  it('opens the Accessibility pane once and removes the toast when it is open', async () => {
    let opened: (result: unknown) => void = () => undefined;
    await send('toast:show', pressPaste);
    command.mockReturnValueOnce(new Promise((resolve) => (opened = resolve)));
    await press('Open System Settings');
    await press('Open System Settings');
    expect(callsTo('toast_action')).toEqual([{ toastId: 9, action: 'openAccessibility' }]);
    expect(toastText()).toHaveLength(1);
    opened({ kind: 'opened' });
    await flushPromises();
    expect(toastText()).toEqual([]);
    expect(callsTo('toast_dismiss')).toEqual([]);
  });

  it('keeps the toast while the folder dialog is open and gives it its full time after a cancel', async () => {
    let close: (result: unknown) => void = () => undefined;
    await send('toast:show', saveFailed);
    await vi.advanceTimersByTimeAsync(14_000);
    command.mockReturnValueOnce(new Promise((resolve) => (close = resolve)));
    await press('Choose folder…');
    await vi.advanceTimersByTimeAsync(60_000);
    expect(callsTo('toast_dismiss')).toEqual([]);
    close({ kind: 'cancelled' });
    await flushPromises();
    await vi.advanceTimersByTimeAsync(14_999);
    expect(wrapper.find('[data-test="toast-action"]').exists()).toBe(true);
    await vi.advanceTimersByTimeAsync(1);
    expect(callsTo('toast_dismiss')).toEqual([{ toastId: 7 }]);
    expect(toastText()).toEqual([]);
  });

  it('does not restart the toast timer when the pointer leaves it for the folder dialog', async () => {
    await send('toast:show', saveFailed);
    await wrapper.get('[data-test="toast"]').trigger('mouseenter');
    command.mockReturnValueOnce(new Promise(() => undefined));
    await press('Choose folder…');
    await wrapper.get('[data-test="toast"]').trigger('mouseleave');
    await vi.advanceTimersByTimeAsync(60_000);
    expect(callsTo('toast_dismiss')).toEqual([]);
    expect(toastText()).toHaveLength(1);
  });

  it('offers a retry after a folder dialog that stayed open for long fails', async () => {
    let fail: (error: unknown) => void = () => undefined;
    await send('toast:show', saveFailed);
    command.mockReturnValueOnce(new Promise((_resolve, reject) => (fail = reject)));
    await press('Choose folder…');
    await vi.advanceTimersByTimeAsync(60_000);
    fail(failure('save-failed'));
    await flushPromises();
    command.mockReturnValueOnce({ kind: 'saved', fileName: 'a.png' });
    await press('Choose folder…');
    expect(callsTo('toast_action')).toHaveLength(2);
    expect(toastText()).toEqual([]);
  });

  it.each<[ErrorCode, string, boolean]>([
    ['not-found', 'This item is no longer available.', false],
    ['save-failed', "Couldn't save the image.", true],
  ])('shows %s from the folder action inside the toast', async (code, message, retry) => {
    await send('toast:show', saveFailed);
    command.mockImplementationOnce(() => {
      throw failure(code);
    });
    await press('Choose folder…');
    expect(wrapper.get('[role="alert"]').text()).toBe(message);
    expect(wrapper.find('[data-test="toast-action"]').exists()).toBe(retry);
  });

  it.each<[ErrorCode, string]>([
    ['not-found', 'This item is no longer available.'],
    ['save-failed', "Couldn't save the image."],
  ])(
    'shows %s without a retry when the toast was closed behind the dialog',
    async (code, message) => {
      let fail: (error: unknown) => void = () => undefined;
      await send('toast:show', saveFailed);
      command.mockReturnValueOnce(new Promise((_resolve, reject) => (fail = reject)));
      await press('Choose folder…');
      await send('toast:hide', { id: 7 });
      await vi.advanceTimersByTimeAsync(200);
      const before = callsTo('quick_card_layout').length;
      fail(failure(code));
      await flushPromises();
      expect(wrapper.get('[role="alert"]').text()).toBe(message);
      expect(wrapper.find('[data-test="toast-action"]').exists()).toBe(false);
      expect(callsTo('quick_card_layout').length).toBe(before + 1);
      await vi.advanceTimersByTimeAsync(8_000);
      expect(toastText()).toEqual([]);
    },
  );
});
