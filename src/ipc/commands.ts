import { invoke, type InvokeArgs, type InvokeOptions } from '@tauri-apps/api/core';
import { GlintError, internalError, toGlintError } from './errors';
import {
  commandResultGuards,
  isEditorExportMetaView,
  isEditorExportView,
  isFinishMetaView,
  isFinishOutcomeView,
  type Guard,
} from './guards';
import type {
  CommandArgs,
  CommandName,
  CommandResult,
  EditorExportMetaView,
  EditorExportView,
  FinishMetaView,
  FinishOutcomeView,
} from './types';

async function call<T>(
  guard: Guard<T>,
  name: CommandName,
  args: InvokeArgs,
  options?: InvokeOptions,
): Promise<T> {
  let result: unknown;
  try {
    result = await invoke<unknown>(name, args, options);
  } catch (e) {
    throw toGlintError(e);
  }
  if (!guard(result)) throw internalError();
  return result;
}

export function invokeCommand<K extends CommandName>(
  name: K,
  args: CommandArgs[K],
): Promise<CommandResult[K]> {
  const guard: Guard<CommandResult[K]> = commandResultGuards[name];
  return call(guard, name, args as InvokeArgs);
}

const MAX_EXPORT_MS = 60_000;

function exportHeaders(meta: object, exportMs: number | undefined): Record<string, string> {
  const headers: Record<string, string> = { 'x-glintshot-meta': JSON.stringify(meta) };
  const ms = exportMs === undefined ? Number.NaN : Math.round(exportMs);
  if (ms >= 0 && ms <= MAX_EXPORT_MS) headers['x-glintshot-export-ms'] = String(ms);
  return headers;
}

function invalidInput(): GlintError {
  return new GlintError('invalid-input', 'error.invalid-input', {});
}

export async function finishCapture(
  meta: FinishMetaView,
  rgba: Uint8Array,
  exportMs?: number,
): Promise<FinishOutcomeView> {
  if (!isFinishMetaView(meta) || rgba.length !== meta.width * meta.height * 4) {
    throw invalidInput();
  }
  const { x, y, width, height } = meta.rect;
  const header = {
    capture: meta.capture,
    monitor: meta.monitor,
    width: meta.width,
    height: meta.height,
    action: meta.action,
    rect: { x, y, width, height },
    source: meta.source,
  };
  const headers = exportHeaders(header, exportMs);
  return call(isFinishOutcomeView, 'overlay_finish', rgba, { headers });
}

export async function exportEditor(
  meta: EditorExportMetaView,
  rgba: Uint8Array,
  exportMs?: number,
): Promise<EditorExportView> {
  if (!isEditorExportMetaView(meta) || rgba.length !== meta.width * meta.height * 4) {
    throw invalidInput();
  }
  const header = {
    width: meta.width,
    height: meta.height,
    scale: meta.scale,
    revision: meta.revision,
    action: meta.action,
    thenClose: meta.thenClose,
  };
  const headers = exportHeaders(header, exportMs);
  return call(isEditorExportView, 'editor_export', rgba, { headers });
}
