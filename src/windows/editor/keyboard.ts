import { isRedo, isUndo, toolForKey } from '../../annotation';
import type { KeyLike, Platform, ToolId, ToolKeys } from '../../annotation';
import {
  hasPrimaryModifier,
  isBare,
  isCopy,
  isDelete,
  pressesLetter,
} from '../../annotation-ui/keys';

export type EditorKey =
  | {
      kind:
        | 'undo'
        | 'redo'
        | 'copy'
        | 'save'
        | 'save-as'
        | 'close'
        | 'zoom-in'
        | 'zoom-out'
        | 'zoom-fit'
        | 'zoom-actual'
        | 'delete'
        | 'crop-apply'
        | 'crop-cancel'
        | 'clear-selection'
        | 'none';
    }
  | { kind: 'tool'; tool: ToolId };

export interface EditorKeyContext {
  cropping: boolean;
  textFocused: boolean;
  toolKeys: ToolKeys;
  platform: Platform;
}

export const EDITOR_TOOLS = [
  'select',
  'arrow',
  'rect',
  'ellipse',
  'line',
  'pen',
  'text',
  'highlighter',
  'mosaic',
  'step',
  'image',
  'crop',
] as const satisfies readonly ToolId[];

export const SAVE_LETTER = 'S';

const CLOSE_LETTER = 'W';
const NONE: EditorKey = Object.freeze({ kind: 'none' });

function pressesDigit(e: KeyLike, digit: '0' | '1'): boolean {
  return e.key === digit || (!e.shiftKey && e.code === `Digit${digit}`);
}

function windowCommand(e: KeyLike): EditorKey | null {
  if (pressesLetter(e, SAVE_LETTER)) return { kind: e.shiftKey ? 'save-as' : 'save' };
  if (pressesLetter(e, CLOSE_LETTER) && !e.shiftKey) return { kind: 'close' };
  if (e.key === '+' || e.key === '=') return { kind: 'zoom-in' };
  if (e.key === '-') return { kind: 'zoom-out' };
  if (pressesDigit(e, '0')) return { kind: 'zoom-fit' };
  return pressesDigit(e, '1') ? { kind: 'zoom-actual' } : null;
}

export function editorKey(e: KeyLike, ctx: EditorKeyContext): EditorKey {
  const { platform, cropping, toolKeys, textFocused } = ctx;
  const command = hasPrimaryModifier(e, platform) && !e.altKey ? windowCommand(e) : null;
  if (command) return command;
  if (textFocused) return NONE;
  if (isUndo(e, platform)) return { kind: 'undo' };
  if (isRedo(e, platform)) return { kind: 'redo' };
  if (isCopy(e, platform)) return { kind: 'copy' };
  if (e.key === 'Escape') return { kind: cropping ? 'crop-cancel' : 'clear-selection' };
  if (cropping && e.key === 'Enter' && isBare(e)) return { kind: 'crop-apply' };
  if (isDelete(e)) return { kind: 'delete' };
  const tool = toolForKey(e, toolKeys, textFocused);
  return tool ? { kind: 'tool', tool } : NONE;
}
