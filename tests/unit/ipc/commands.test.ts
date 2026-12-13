import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { exportEditor, finishCapture, invokeCommand } from '../../../src/ipc/commands';
import { GlintError } from '../../../src/ipc/errors';
import type { EditorExportMetaView, FinishMetaView } from '../../../src/ipc/types';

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
    mockIPC(() => ({ kind: 'shot', shotId: 11 }));
    const spy = vi.spyOn(internals(), 'invoke');
    const rgba = new Uint8Array(2 * 1 * 4);
    await expect(finishCapture({ ...meta }, rgba)).resolves.toEqual({
      kind: 'shot',
      shotId: 11,
    });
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
    mockIPC(() => ({ kind: 'shot', shotId: 11 }));
    const spy = vi.spyOn(internals(), 'invoke');
    await finishCapture(meta, new Uint8Array(8), ms);
    const options = spy.mock.calls[0]?.[2] as { headers: Record<string, string> };
    expect(options.headers['x-glintshot-export-ms']).toBe(header);
  });

  it.each([undefined, -1, 60_001, Number.NaN, Number.POSITIVE_INFINITY])(
    'omits an export time of %s',
    async (ms) => {
      mockIPC(() => ({ kind: 'shot', shotId: 11 }));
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
    const handler = vi.fn(() => ({ kind: 'shot', shotId: 1 }));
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

describe('exportEditor', () => {
  const meta: EditorExportMetaView = {
    width: 2,
    height: 1,
    scale: 2,
    revision: 12,
    action: 'saveAs',
    thenClose: true,
  };
  const saved = { kind: 'saved', fileName: 'a.png', clean: true, close: true };

  it('sends raw rgba with the strict camelCase meta header', async () => {
    mockIPC(() => saved);
    const spy = vi.spyOn(internals(), 'invoke');
    const rgba = new Uint8Array(2 * 1 * 4);
    await expect(exportEditor({ ...meta }, rgba, 41.6)).resolves.toEqual(saved);
    expect(spy).toHaveBeenCalledTimes(1);
    const [cmd, body, options] = spy.mock.calls[0] ?? [];
    expect(cmd).toBe('editor_export');
    expect(body).toBe(rgba);
    expect((options as { headers: Record<string, string> }).headers).toEqual({
      'x-glintshot-meta':
        '{"width":2,"height":1,"scale":2,"revision":12,"action":"saveAs","thenClose":true}',
      'x-glintshot-export-ms': '42',
    });
  });

  it('returns the copied result and omits an export time out of range', async () => {
    mockIPC(() => ({ kind: 'copied' }));
    const spy = vi.spyOn(internals(), 'invoke');
    const copy: EditorExportMetaView = { ...meta, action: 'copy', thenClose: false };
    await expect(exportEditor(copy, new Uint8Array(8), 60_001)).resolves.toEqual({
      kind: 'copied',
    });
    const options = spy.mock.calls[0]?.[2] as { headers: Record<string, string> };
    expect(Object.keys(options.headers)).toEqual(['x-glintshot-meta']);
  });

  it.each([
    [{ ...meta, action: 'pin' }, 8],
    [{ ...meta, width: 0 }, 0],
    [{ ...meta, scale: 0 }, 8],
    [{ ...meta, revision: -1 }, 8],
    [{ ...meta, path: '/Users/me/a.png' }, 8],
    [meta, 7],
  ])('rejects invalid input %j without invoking', async (badMeta, length) => {
    const handler = vi.fn(() => saved);
    mockIPC(handler);
    const error = await exportEditor(badMeta as EditorExportMetaView, new Uint8Array(length)).catch(
      (e: unknown) => e,
    );
    expect(error).toBeInstanceOf(GlintError);
    expect((error as GlintError).code).toBe('invalid-input');
    expect(handler).not.toHaveBeenCalled();
  });

  it('rejects a result that is no export view and maps backend failures', async () => {
    mockIPC(() => ({ kind: 'saved', fileName: 'a.png' }));
    await expect(exportEditor(meta, new Uint8Array(8))).rejects.toMatchObject({
      code: 'internal',
    });
    mockIPC(() => {
      throw { code: 'save-target-invalid', messageKey: 'error.save-target-invalid', params: {} };
    });
    await expect(exportEditor(meta, new Uint8Array(8))).rejects.toMatchObject({
      code: 'save-target-invalid',
      messageKey: 'error.save-target-invalid',
    });
  });
});

describe('editor commands', () => {
  it('sends the dirty report and accepts null', async () => {
    const calls: Array<[string, unknown]> = [];
    mockIPC((cmd, payload) => {
      calls.push([cmd, payload]);
      return null;
    });
    await expect(invokeCommand('editor_dirty', { revision: 3, dirty: true })).resolves.toBeNull();
    await expect(invokeCommand('editor_painted', {})).resolves.toBeNull();
    await expect(invokeCommand('editor_close', {})).resolves.toBeNull();
    expect(calls).toEqual([
      ['editor_dirty', { revision: 3, dirty: true }],
      ['editor_painted', {}],
      ['editor_close', {}],
    ]);
    await expect(invokeCommand('editor_open', {})).rejects.toMatchObject({ code: 'internal' });
  });
});
