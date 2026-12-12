import { clearMocks, mockIPC, mockWindows } from '@tauri-apps/api/mocks';
import { flushPromises } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { effectScope } from 'vue';
import { useEvent } from '../../../src/ipc/use-event';
import { routeTauriEvents } from '../../setup/tauri-events';

function reportsOf(calls: readonly (readonly [string, unknown])[]): unknown[] {
  return calls.filter(([cmd]) => cmd === 'report_frontend_error').map(([, args]) => args);
}

beforeEach(() => {
  mockWindows('quick-card');
  vi.spyOn(console, 'error').mockImplementation(() => undefined);
});

afterEach(() => {
  clearMocks();
  vi.restoreAllMocks();
});

describe('useEvent', () => {
  it('reports a failed subscription once, also after the scope ends', async () => {
    const calls: Array<[string, unknown]> = [];
    mockIPC((cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'plugin:event|listen') throw new Error('listen refused');
      return null;
    });
    const scope = effectScope();
    await scope.run(() => useEvent('quick-card', 'quick-card:hide', vi.fn()));
    expect(reportsOf(calls)).toHaveLength(1);
    scope.stop();
    await flushPromises();
    expect(reportsOf(calls)).toHaveLength(1);
  });

  it('reports a failed removal when the scope ends', async () => {
    const calls: Array<[string, unknown]> = [];
    mockIPC((cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'plugin:event|unlisten') throw new Error('unlisten refused');
      return 1;
    });
    const scope = effectScope();
    await scope.run(() => useEvent('quick-card', 'quick-card:hide', vi.fn()));
    expect(reportsOf(calls)).toHaveLength(0);
    scope.stop();
    await flushPromises();
    expect(reportsOf(calls)).toHaveLength(1);
  });

  it('removes a listener whose subscription resolves after the scope ended', async () => {
    let hostReady = (): void => undefined;
    const { listening } = routeTauriEvents(
      'quick-card',
      undefined,
      new Promise<void>((resolve) => {
        hostReady = resolve;
      }),
    );
    const scope = effectScope();
    const subscribed = scope.run(() => useEvent('quick-card', 'quick-card:hide', vi.fn()));
    scope.stop();
    hostReady();
    await subscribed;
    await flushPromises();
    expect(listening('quick-card:hide')).toBe(false);
  });
});
