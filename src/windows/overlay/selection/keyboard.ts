import { isRedo, isUndo, toolForKey } from '../../../annotation';
import type { Box, KeyLike, Platform, ToolId, ToolKeys } from '../../../annotation';
import { isCopy, isDelete } from '../../../annotation-ui/keys';
import { MIN_SELECTION_PX, moveWithin } from '../../../annotation-ui/selection-machine';
import type { CaptureIntent } from '../../../ipc/types';

export type OverlayKey =
  | { kind: 'rect'; rect: Box }
  | { kind: 'confirm' }
  | { kind: 'copy' }
  | { kind: 'undo' }
  | { kind: 'redo' }
  | { kind: 'delete' }
  | { kind: 'deselect-tool' }
  | { kind: 'clear-selection' }
  | { kind: 'close' }
  | { kind: 'aim'; dx: number; dy: number }
  | { kind: 'corner' }
  | { kind: 'window'; by: 1 | -1 }
  | { kind: 'take-window' }
  | { kind: 'tool'; tool: ToolId }
  | { kind: 'none' };

export interface OverlayKeyContext {
  rect: Box | null;
  corner: boolean;
  bounds: Box;
  tool: ToolId | null;
  textFocused: boolean;
  toolKeys: ToolKeys;
  platform: Platform;
  scale: number;
  intent: CaptureIntent;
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
] as const satisfies readonly Exclude<ToolId, 'crop'>[];

const NUDGE_CSS_PX = 1;
const LARGE_NUDGE_CSS_PX = 10;
const AIM_CSS_PX = 10;
const LARGE_AIM_CSS_PX = 100;
const FINE_AIM_CSS_PX = 1;
const NONE: OverlayKey = Object.freeze({ kind: 'none' });

const arrows: Readonly<Record<string, { x: number; y: number }>> = {
  ArrowLeft: { x: -1, y: 0 },
  ArrowRight: { x: 1, y: 0 },
  ArrowUp: { x: 0, y: -1 },
  ArrowDown: { x: 0, y: 1 },
};

function resizeLength(length: number, delta: number, available: number): number {
  return Math.min(available, Math.max(MIN_SELECTION_PX, length + delta));
}

function arrowStep(e: KeyLike, cssPx: number, scale: number): { dx: number; dy: number } | null {
  if (e.metaKey || e.ctrlKey || !Object.hasOwn(arrows, e.key)) return null;
  const direction = arrows[e.key];
  if (!direction) return null;
  const step = Math.max(1, Math.round(cssPx * scale));
  return { dx: direction.x * step, dy: direction.y * step };
}

function nudge(e: KeyLike, rect: Box, ctx: OverlayKeyContext): Box | null {
  const step = arrowStep(e, e.shiftKey ? LARGE_NUDGE_CSS_PX : NUDGE_CSS_PX, ctx.scale);
  if (!step) return null;
  const { dx, dy } = step;
  const { bounds } = ctx;
  if (!e.altKey) return moveWithin(rect, { x: rect.x + dx, y: rect.y + dy }, bounds);
  return {
    ...rect,
    width: resizeLength(rect.width, dx, bounds.x + bounds.width - rect.x),
    height: resizeLength(rect.height, dy, bounds.y + bounds.height - rect.y),
  };
}

function aimCssPx(e: KeyLike): number {
  if (e.shiftKey) return LARGE_AIM_CSS_PX;
  return e.altKey ? FINE_AIM_CSS_PX : AIM_CSS_PX;
}

function startKey(e: KeyLike, { corner, scale }: OverlayKeyContext): OverlayKey {
  const step = arrowStep(e, aimCssPx(e), scale);
  if (step) return { kind: 'aim', ...step };
  if (e.altKey || e.metaKey || e.ctrlKey) return NONE;
  if (e.key === 'Tab' && !corner) return { kind: 'window', by: e.shiftKey ? -1 : 1 };
  if (e.shiftKey) return NONE;
  if (e.key === ' ') return { kind: 'corner' };
  if (e.key === 'Enter') return { kind: corner ? 'corner' : 'take-window' };
  return NONE;
}

function offeredKeys(keys: ToolKeys): ToolKeys {
  return Object.fromEntries(OVERLAY_TOOLS.map((tool) => [tool, keys[tool]]));
}

function escapeStep(ctx: OverlayKeyContext): OverlayKey {
  if (ctx.tool) return { kind: 'deselect-tool' };
  return ctx.rect || ctx.corner ? { kind: 'clear-selection' } : { kind: 'close' };
}

export function overlayKey(e: KeyLike, ctx: OverlayKeyContext): OverlayKey {
  if (ctx.textFocused) return NONE;
  if (e.key === 'Escape') return escapeStep(ctx);
  const annotates = ctx.intent === 'capture';
  if (annotates && isUndo(e, ctx.platform)) return { kind: 'undo' };
  if (annotates && isRedo(e, ctx.platform)) return { kind: 'redo' };
  if (!ctx.rect) return startKey(e, ctx);
  if (e.key === 'Enter') return { kind: 'confirm' };
  const rect = nudge(e, ctx.rect, ctx);
  if (rect) return { kind: 'rect', rect };
  if (!annotates) return NONE;
  if (isDelete(e)) return { kind: 'delete' };
  if (isCopy(e, ctx.platform)) return { kind: 'copy' };
  const tool = toolForKey(e, offeredKeys(ctx.toolKeys), ctx.textFocused);
  return tool ? { kind: 'tool', tool } : NONE;
}
