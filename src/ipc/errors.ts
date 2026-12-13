import { invoke } from '@tauri-apps/api/core';
import { isCommandErrorView } from './guards';
import type { CommandErrorView, ErrorCode, FrontendContext } from './types';

export class GlintError extends Error {
  readonly code: ErrorCode;
  readonly messageKey: string;
  readonly params: Readonly<Record<string, string>>;

  constructor(code: ErrorCode, messageKey: string, params: Readonly<Record<string, string>>) {
    super(code);
    this.name = 'GlintError';
    this.code = code;
    this.messageKey = messageKey;
    this.params = Object.freeze({ ...params });
  }
}

export function internalError(): GlintError {
  return new GlintError('internal', 'error.internal', {});
}

export function toGlintError(e: unknown): GlintError {
  if (e instanceof GlintError) return e;
  if (isCommandErrorView(e)) return new GlintError(e.code, e.messageKey, e.params);
  return internalError();
}

export function reportError(where: FrontendContext, e: GlintError): void {
  const code = e.code;
  Promise.resolve()
    .then(() => invoke('report_frontend_error', { code, where }))
    .catch(() => {
      console.error(`glintshot: report_frontend_error failed for ${code} in ${where}`);
    });
}

export function shownError(
  where: FrontendContext,
  e: unknown,
  expected: ReadonlySet<ErrorCode>,
): CommandErrorView {
  const error = toGlintError(e);
  if (!expected.has(error.code)) reportError(where, error);
  return { code: error.code, messageKey: error.messageKey, params: { ...error.params } };
}
