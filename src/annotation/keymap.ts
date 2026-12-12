import type { ToolId } from './types';

export type Platform = 'macos' | 'windows';

export type ToolKeys = Readonly<Partial<Record<ToolId, string>>>;

export interface KeyLike {
  key: string;
  code: string;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  ctrlKey: boolean;
}

const printableAscii = /^[\x21-\x7e]$/;
const asciiLetter = /^[A-Za-z]$/;

function asciiLower(s: string): string {
  return s.replace(/[A-Z]/g, (c) => String.fromCharCode(c.charCodeAt(0) + 32));
}

function asciiUpper(s: string): string {
  return s.replace(/[a-z]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 32));
}

function matchesKey(e: KeyLike, binding: string): boolean {
  if (printableAscii.test(e.key)) return asciiLower(e.key) === asciiLower(binding);
  return asciiLetter.test(binding) && e.code === `Key${asciiUpper(binding)}`;
}

export function toolForKey(e: KeyLike, keys: ToolKeys, textFocused: boolean): ToolId | null {
  if (textFocused || e.shiftKey || e.altKey || e.metaKey || e.ctrlKey) return null;
  for (const [tool, binding] of Object.entries(keys) as [ToolId, string | undefined][]) {
    if (binding !== undefined && matchesKey(e, binding)) return tool;
  }
  return null;
}

function primary(e: KeyLike, p: Platform): boolean {
  if (e.altKey) return false;
  return p === 'macos' ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
}

export function isUndo(e: KeyLike, p: Platform): boolean {
  return primary(e, p) && !e.shiftKey && matchesKey(e, 'z');
}

export function isRedo(e: KeyLike, p: Platform): boolean {
  if (!primary(e, p)) return false;
  if (e.shiftKey && matchesKey(e, 'z')) return true;
  return p === 'windows' && !e.shiftKey && matchesKey(e, 'y');
}
