import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { GlintError, reportError, toGlintError } from '../../../src/ipc/errors';

afterEach(() => {
  clearMocks();
  vi.restoreAllMocks();
});

describe('GlintError', () => {
  it('carries code, message key and frozen params', () => {
    const error = new GlintError('save-failed', 'error.save-failed', { folder: 'Glintshot' });
    expect(error).toBeInstanceOf(Error);
    expect(error.name).toBe('GlintError');
    expect(error.message).toBe('save-failed');
    expect(error.code).toBe('save-failed');
    expect(error.messageKey).toBe('error.save-failed');
    expect(error.params).toEqual({ folder: 'Glintshot' });
    expect(Object.isFrozen(error.params)).toBe(true);
  });
});

describe('toGlintError', () => {
  it('returns an existing GlintError unchanged', () => {
    const error = new GlintError('not-found', 'error.not-found', {});
    expect(toGlintError(error)).toBe(error);
  });

  it('maps a CommandErrorView from the backend', () => {
    const error = toGlintError({
      code: 'autostart-failed',
      messageKey: 'settings.general.launchError',
      params: {},
    });
    expect(error.code).toBe('autostart-failed');
    expect(error.messageKey).toBe('settings.general.launchError');
  });

  it.each([
    'boom',
    new Error('raw'),
    { code: 'weird', messageKey: 'x', params: {} },
    null,
    undefined,
  ])('maps unknown shape %s to internal', (input) => {
    const error = toGlintError(input);
    expect(error.code).toBe('internal');
    expect(error.messageKey).toBe('error.internal');
    expect(error.params).toEqual({});
  });
});

describe('reportError', () => {
  it('invokes report_frontend_error with the code and context only', async () => {
    const calls: Array<[string, unknown]> = [];
    mockIPC((cmd, payload) => {
      calls.push([cmd, payload]);
      return null;
    });
    reportError('settings', new GlintError('save-failed', 'error.save-failed', { folder: 'x' }));
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    expect(calls[0]).toEqual(['report_frontend_error', { code: 'save-failed', where: 'settings' }]);
  });

  it('never throws when reporting fails and logs the failure', async () => {
    const log = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    mockIPC(() => {
      throw new Error('ipc down');
    });
    expect(() => reportError('overlay', toGlintError('x'))).not.toThrow();
    await vi.waitFor(() => expect(log).toHaveBeenCalledTimes(1));
  });

  it('never throws without a Tauri runtime', async () => {
    const log = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    expect(() => reportError('overlay', toGlintError('x'))).not.toThrow();
    await vi.waitFor(() => expect(log).toHaveBeenCalledTimes(1));
  });
});
