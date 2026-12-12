import { isRedo, isUndo, toolForKey } from '../../../annotation';
import type { Box, KeyLike, Platform, ToolId, ToolKeys } from '../../../annotation';
import type { ToolbarTool } from '../../../annotation-ui/toolbar-items';
import type { OverlayMode } from '../../../ipc/types';
import { MIN_SELECTION_PX, moveWithin } from './selection-machine';

export type OverlayKey =
  | { kind: 'rect'; rect: Box }
  | { kind: 'confirm' }
  | { kind: 'copy' }
  | { kind: 'undo' }
  | { kind: 'redo' }
  | { kind: 'delete' }
  | { kind: 'toggle-mode' }
  | { kind: 'area-mode' }
  | { kind: 'deselect-tool' }
  | { kind: 'clear-selection' }
  | { kind: 'close' }
  | { kind: 'tool'; tool: ToolId }
  | { kind: 'none' };

export interface OverlayKeyContext {
  rect: Box | null;
  bounds: Box;
  tool: ToolId | null;
  textFocused: boolean;
  toolKeys: ToolKeys;
  platform: Platform;
  scale: number;
  mode: OverlayMode;
}

export const OVERLAY_TOOLS = [
  'select',
  'rect',
  'ellipse',
  'line',
  'arrow',
  'pen',
  'highlighter',
  'mosaic',
  'text',
  'step',
  'image',
] as const satisfies readonly ToolbarTool[];

export const UNDO_LETTER = 'Z';
export const COPY_LETTER = 'C';

const NUDGE_CSS_PX = 1;
const LARGE_NUDGE_CSS_PX = 10;
const NONE: OverlayKey = Object.freeze({ kind: 'none' });

const arrows: Readonly<Record<string, { x: number; y: number }>> = {
  ArrowLeft: { x: -1, y: 0 },
  ArrowRight: { x: 1, y: 0 },
  ArrowUp: { x: 0, y: -1 },
  ArrowDown: { x: 0, y: 1 },
};

const printableAscii = /^[\x21-\x7e]$/;

export function hasPrimaryModifier(e: KeyLike, platform: Platform): boolean {
  return platform === 'macos' ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
}

export function pressesLetter(e: KeyLike, letter: string): boolean {
  if (!printableAscii.test(e.key)) return e.code === `Key${letter}`;
  return e.key.localeCompare(letter, 'en', { sensitivity: 'base' }) === 0;
}

function isCopy(e: KeyLike, platform: Platform): boolean {
  return (
    hasPrimaryModifier(e, platform) && !e.shiftKey && !e.altKey && pressesLetter(e, COPY_LETTER)
  );
}

function resizeLength(length: number, delta: number, available: number): number {
  return Math.min(available, Math.max(MIN_SELECTION_PX, length + delta));
}

function nudge(e: KeyLike, rect: Box, ctx: OverlayKeyContext): Box | null {
  if (e.metaKey || e.ctrlKey || !Object.hasOwn(arrows, e.key)) return null;
  const direction = arrows[e.key];
  if (!direction) return null;
  const css = e.shiftKey ? LARGE_NUDGE_CSS_PX : NUDGE_CSS_PX;
  const step = Math.max(1, Math.round(css * ctx.scale));
  const dx = direction.x * step;
  const dy = direction.y * step;
  const { bounds } = ctx;
  if (!e.altKey) return moveWithin(rect, { x: rect.x + dx, y: rect.y + dy }, bounds);
  return {
    ...rect,
    width: resizeLength(rect.width, dx, bounds.x + bounds.width - rect.x),
    height: resizeLength(rect.height, dy, bounds.y + bounds.height - rect.y),
  };
}

function offeredKeys(keys: ToolKeys): ToolKeys {
  return Object.fromEntries(OVERLAY_TOOLS.map((tool) => [tool, keys[tool]]));
}

function isBare(e: KeyLike): boolean {
  return !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey;
}

function isDelete(e: KeyLike): boolean {
  return (e.key === 'Delete' || e.key === 'Backspace') && isBare(e);
}

function escapeStep(ctx: OverlayKeyContext): OverlayKey {
  if (ctx.mode === 'window') return { kind: 'area-mode' };
  if (ctx.tool) return { kind: 'deselect-tool' };
  return ctx.rect ? { kind: 'clear-selection' } : { kind: 'close' };
}

export function overlayKey(e: KeyLike, ctx: OverlayKeyContext): OverlayKey {
  if (ctx.textFocused) return NONE;
  if (e.key === 'Escape') return escapeStep(ctx);
  if (isUndo(e, ctx.platform)) return { kind: 'undo' };
  if (isRedo(e, ctx.platform)) return { kind: 'redo' };
  if (!ctx.rect) return e.key === ' ' && isBare(e) ? { kind: 'toggle-mode' } : NONE;
  if (e.key === 'Enter') return { kind: 'confirm' };
  if (isDelete(e)) return { kind: 'delete' };
  if (isCopy(e, ctx.platform)) return { kind: 'copy' };
  const rect = nudge(e, ctx.rect, ctx);
  if (rect) return { kind: 'rect', rect };
  const tool = toolForKey(e, offeredKeys(ctx.toolKeys), ctx.textFocused);
  return tool ? { kind: 'tool', tool } : NONE;
}
