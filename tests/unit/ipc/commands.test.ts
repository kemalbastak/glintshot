import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { finishCapture, invokeCommand } from '../../../src/ipc/commands';
import { GlintError } from '../../../src/ipc/errors';
import type { FinishMetaView } from '../../../src/ipc/types';

afterEach(() => {
  clearMocks();
  vi.restoreAllMocks();
});

const permission = { screenRecording: 'notGranted', requestedThisSession: true };

interface TauriInternals {
  invoke: (cmd: string, args: unknown, options?: unknown) => Promise<unknown>;
}

function internals(): TauriInternals {
  return (window as unknown as { __TAURI_INTERNALS__: TauriInternals }).__TAURI_INTERNALS__;
}

describe('invokeCommand', () => {
  it('sends the camelCase args and returns the validated result', async () => {
    const calls: Array<[string, unknown]> = [];
    mockIPC((cmd, payload) => {
      calls.push([cmd, payload]);
      return permission;
    });
    await expect(invokeCommand('permission_status', {})).resolves.toEqual(permission);
    await expect(
      invokeCommand('quick_card_hover', { shotId: 3, hovering: true }),
    ).rejects.toMatchObject({ code: 'internal' });
    expect(calls).toEqual([
      ['permission_status', {}],
      ['quick_card_hover', { shotId: 3, hovering: true }],
    ]);
  });

  it('rejects with the backend CommandError as GlintError', async () => {
    mockIPC(() => {
      throw { code: 'not-found', messageKey: 'error.not-found', params: {} };
    });
    const error = await invokeCommand('toast_dismiss', { toastId: 1 }).catch((e: unknown) => e);
    expect(error).toBeInstanceOf(GlintError);
    expect((error as GlintError).code).toBe('not-found');
  });

  it('rejects with internal when the result does not match its DTO', async () => {
    mockIPC(() => ({ screenRecording: 'maybe', requestedThisSession: true }));
    const error = await invokeCommand('permission_status', {}).catch((e: unknown) => e);
    expect(error).toBeInstanceOf(GlintError);
    expect((error as GlintError).code).toBe('internal');
  });

  it('accepts only raw bytes for a picked image', async () => {
    const bytes = Uint8Array.of(1, 2, 3).buffer;
    mockIPC(() => bytes);
    await expect(invokeCommand('insert_image_pick', {})).resolves.toBe(bytes);
    for (const result of [[1, 2, 3], null, 'AQID']) {
      mockIPC(() => result);
      await expect(invokeCommand('insert_image_pick', {})).rejects.toMatchObject({
        code: 'internal',
      });
    }
  });

  it('accepts null for unit commands', async () => {
    mockIPC(() => null);
    await expect(invokeCommand('overlay_ready', { monitorId: 1 })).resolves.toBeNull();
  });
});

describe('finishCapture', () => {
  const meta: FinishMetaView = {
    capture: 4,
    monitor: 1,
    width: 2,
    height: 1,
    action: 'copy',
    rect: { x: 40, y: 21, width: 4, height: 2 },
    source: 'window',
  };

  it('sends raw rgba with the strict camelCase meta header', async () => {
    mockIPC(() => ({ shotId: 11 }));
    const spy = vi.spyOn(internals(), 'invoke');
    const rgba = new Uint8Array(2 * 1 * 4);
    await expect(finishCapture({ ...meta }, rgba)).resolves.toEqual({ shotId: 11 });
    expect(spy).toHaveBeenCalledTimes(1);
    const [cmd, body, options] = spy.mock.calls[0] ?? [];
    expect(cmd).toBe('overlay_finish');
    expect(body).toBe(rgba);
    const header = (options as { headers: Record<string, string> }).headers['x-glintshot-meta'];
    expect(header).toBe(
      '{"capture":4,"monitor":1,"width":2,"height":1,"action":"copy",' +
        '"rect":{"x":40,"y":21,"width":4,"height":2},"source":"window"}',
    );
    expect(new TextEncoder().encode(header).length).toBeLessThanOrEqual(1024);
  });

  it.each([
    [125, '125'],
    [0, '0'],
    [12.6, '13'],
    [60_000, '60000'],
  ])('sends export time %d ms as the x-glintshot-export-ms header', async (ms, header) => {
    mockIPC(() => ({ shotId: 11 }));
    const spy = vi.spyOn(internals(), 'invoke');
    await finishCapture(meta, new Uint8Array(8), ms);
    const options = spy.mock.calls[0]?.[2] as { headers: Record<string, string> };
    expect(options.headers['x-glintshot-export-ms']).toBe(header);
  });

  it.each([undefined, -1, 60_001, Number.NaN, Number.POSITIVE_INFINITY])(
    'omits an export time of %s',
    async (ms) => {
      mockIPC(() => ({ shotId: 11 }));
      const spy = vi.spyOn(internals(), 'invoke');
      await finishCapture(meta, new Uint8Array(8), ms);
      const options = spy.mock.calls[0]?.[2] as { headers: Record<string, string> };
      expect(Object.keys(options.headers)).toEqual(['x-glintshot-meta']);
    },
  );

  it.each([
    [{ ...meta, action: 'delete' }, 8],
    [{ ...meta, width: 0 }, 0],
    [{ ...meta, extra: 'x' }, 8],
    [meta, 7],
  ])('rejects invalid input %j without invoking', async (badMeta, length) => {
    const handler = vi.fn(() => ({ shotId: 1 }));
    mockIPC(handler);
    const error = await finishCapture(badMeta as FinishMetaView, new Uint8Array(length)).catch(
      (e: unknown) => e,
    );
    expect(error).toBeInstanceOf(GlintError);
    expect((error as GlintError).code).toBe('invalid-input');
    expect(handler).not.toHaveBeenCalled();
  });

  it('maps backend failures to GlintError', async () => {
    mockIPC(() => {
      throw { code: 'capture-inactive', messageKey: 'error.capture-inactive', params: {} };
    });
    const error = await finishCapture(meta, new Uint8Array(8)).catch((e: unknown) => e);
    expect((error as GlintError).code).toBe('capture-inactive');
  });
});
