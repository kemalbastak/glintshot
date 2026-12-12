import { clearMocks } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n } from '../../../src/i18n';
import type { CommandErrorView, PermissionView } from '../../../src/ipc/types';
import OnboardingApp from '../../../src/windows/onboarding/OnboardingApp.vue';
import { missingAccessibleNames } from '../../setup/a11y';
import { routeTauriEvents } from '../../setup/tauri-events';

const denied: PermissionView = { screenRecording: 'notGranted', requestedThisSession: false };
const requested: PermissionView = { screenRecording: 'notGranted', requestedThisSession: true };
const granted: PermissionView = { screenRecording: 'granted', requestedThisSession: true };
const internal: CommandErrorView = { code: 'internal', messageKey: 'error.internal', params: {} };

const command = vi.fn<(name: string) => unknown>();
const callsTo = (name: string) => command.mock.calls.filter(([called]) => called === name).length;

let wrapper: VueWrapper;
let permission: () => unknown;
let focused: boolean;

beforeEach(() => {
  vi.useFakeTimers();
  focused = true;
  permission = () => denied;
  vi.spyOn(document, 'hasFocus').mockImplementation(() => focused);
  command
    .mockReset()
    .mockImplementation((name) => (name === 'permission_status' ? permission() : null));
  routeTauriEvents('onboarding', command);
});

afterEach(() => {
  wrapper.unmount();
  clearMocks();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

async function open(): Promise<void> {
  wrapper = mount(OnboardingApp, {
    global: { plugins: [createAppI18n('en')] },
    attachTo: document.body,
  });
  await flushPromises();
}

async function windowEvent(type: 'focus' | 'blur'): Promise<void> {
  window.dispatchEvent(new Event(type));
  await flushPromises();
}

const buttons = () => wrapper.findAll('button').map((b) => b.text());

async function press(name: string): Promise<void> {
  const found = wrapper.findAll('button').find((b) => b.text() === name);
  if (!found) throw new Error(`no button named ${name}`);
  await found.trigger('click');
  await flushPromises();
}

describe('onboarding', () => {
  it('explains the steps and offers every way forward while access is missing', async () => {
    await open();
    expect(wrapper.findAll('ol li')).toHaveLength(3);
    expect(wrapper.get('[role="status"]').text()).toBe('Permission not granted yet');
    expect(buttons()).toEqual(['Open System Settings', 'Request access', 'Restart Glintshot']);
    expect(wrapper.text()).toContain('after Glintshot restarts');
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
  });

  it('checks every 2 s while focused and stops on blur', async () => {
    await open();
    expect(callsTo('permission_status')).toBe(1);
    await vi.advanceTimersByTimeAsync(4_000);
    expect(callsTo('permission_status')).toBe(3);
    await windowEvent('blur');
    await vi.advanceTimersByTimeAsync(10_000);
    expect(callsTo('permission_status')).toBe(3);
    await windowEvent('focus');
    expect(callsTo('permission_status')).toBe(4);
    await vi.advanceTimersByTimeAsync(2_000);
    expect(callsTo('permission_status')).toBe(5);
  });

  it('checks once but does not poll when it opens without focus', async () => {
    focused = false;
    await open();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(callsTo('permission_status')).toBe(1);
  });

  it('stops checking when the window closes', async () => {
    await open();
    wrapper.unmount();
    await vi.advanceTimersByTimeAsync(10_000);
    await windowEvent('focus');
    expect(callsTo('permission_status')).toBe(1);
  });

  it('never runs two checks at once', async () => {
    permission = () => new Promise(() => undefined);
    await open();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(callsTo('permission_status')).toBe(1);
  });

  it('closes itself and stops checking once access is granted', async () => {
    await open();
    permission = () => granted;
    await vi.advanceTimersByTimeAsync(2_000);
    expect(callsTo('onboarding_close')).toBe(1);
    await vi.advanceTimersByTimeAsync(10_000);
    expect(callsTo('permission_status')).toBe(2);
    expect(callsTo('onboarding_close')).toBe(1);
  });

  it('stays open for a restart when access was already granted', async () => {
    permission = () => granted;
    await open();
    expect(callsTo('onboarding_close')).toBe(0);
    expect(wrapper.get('[role="status"]').text()).toBe('Permission granted');
    expect(buttons()).toEqual(['Restart Glintshot', 'Close']);
    await press('Restart Glintshot');
    expect(callsTo('onboarding_restart')).toBe(1);
    await press('Close');
    expect(callsTo('onboarding_close')).toBe(1);
  });

  it('requests access once per session', async () => {
    await open();
    command.mockImplementation((name) => (name === 'request_screen_recording' ? requested : null));
    await press('Request access');
    expect(callsTo('request_screen_recording')).toBe(1);
    expect(buttons()).toEqual(['Open System Settings', 'Restart Glintshot']);
  });

  it('opens System Settings and shows a failure until the next success', async () => {
    await open();
    command.mockImplementationOnce(() => {
      throw internal;
    });
    await press('Open System Settings');
    expect(wrapper.get('[role="alert"]').text()).toBe('Something went wrong.');
    expect(callsTo('report_frontend_error')).toBe(1);
    await press('Open System Settings');
    expect(callsTo('open_screen_recording_settings')).toBe(2);
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
  });

  it('stops polling after a failed check until the window is focused again', async () => {
    permission = () => {
      throw internal;
    };
    await open();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(callsTo('permission_status')).toBe(1);
    expect(wrapper.get('[role="alert"]').text()).toBe('Something went wrong.');
    permission = () => denied;
    await windowEvent('focus');
    expect(callsTo('permission_status')).toBe(2);
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
  });
});
