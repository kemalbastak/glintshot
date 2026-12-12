import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC, mockWindows } from '@tauri-apps/api/mocks';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { onEvent } from '../../../src/ipc/events';
import { routeTauriEvents } from '../../setup/tauri-events';

beforeEach(() => {
  mockWindows('quick-card');
  mockIPC(() => null, { shouldMockEvents: true });
});

afterEach(() => {
  clearMocks();
  vi.restoreAllMocks();
});

describe('onEvent', () => {
  it('delivers validated payloads', async () => {
    const handler = vi.fn();
    await onEvent('quick-card:hide', handler);
    await emit('quick-card:hide', { shotId: 5 });
    expect(handler).toHaveBeenCalledWith({ shotId: 5 });
  });

  it('drops and logs payloads that fail the guard', async () => {
    const log = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const handler = vi.fn();
    await onEvent('capture:end', handler);
    await emit('capture:end', { captureId: 4, reason: 'exploded' });
    expect(handler).not.toHaveBeenCalled();
    expect(log).toHaveBeenCalledTimes(1);
    expect(String(log.mock.calls[0]?.[0])).toContain('capture:end');
  });

  it('receives events sent to its own window and broadcasts, but none sent to another window', async () => {
    const { emitTo, broadcast } = routeTauriEvents('overlay-1');
    const handler = vi.fn();
    await onEvent('quick-card:hide', handler);
    emitTo('overlay-2', 'quick-card:hide', { shotId: 2 });
    emitTo('overlay-1', 'quick-card:hide', { shotId: 1 });
    broadcast('quick-card:hide', { shotId: 3 });
    expect(handler.mock.calls).toEqual([[{ shotId: 1 }], [{ shotId: 3 }]]);
  });

  it('stops delivering after unlisten', async () => {
    const handler = vi.fn();
    const unlisten = await onEvent('permission:changed', handler);
    unlisten();
    await emit('permission:changed', { screenRecording: 'granted', requestedThisSession: false });
    expect(handler).not.toHaveBeenCalled();
  });
});
