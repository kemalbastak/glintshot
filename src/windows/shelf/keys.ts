import { hasPrimaryModifier, isBare, pressesLetter } from '../../annotation-ui/keys';
import type { KeyLike } from '../../annotation';
import type { Platform } from '../../ipc/types';

export type Orientation = 'horizontal' | 'vertical';

export interface KeyFacts extends KeyLike {
  isComposing: boolean;
  repeat: boolean;
}

export interface KeyContext {
  platform: Platform;
  orientation: Orientation;
  focus: 'search' | 'button' | 'other';
}

export type ShelfAction =
  | { kind: 'type' }
  | { kind: 'move'; by: 1 | -1 }
  | { kind: 'section'; by: 1 | -1 }
  | { kind: 'region'; by: 1 | -1 }
  | { kind: 'paste'; plain: boolean }
  | { kind: 'pasteNth'; index: number }
  | { kind: 'pin' }
  | { kind: 'delete' }
  | { kind: 'reveal' }
  | { kind: 'number' }
  | { kind: 'escape' }
  | { kind: 'close' }
  | { kind: 'none' };

const NONE: ShelfAction = { kind: 'none' };
const PIN_LETTER = 'P';
const DIGIT = /^(?:Digit)?([1-9])$/;

const arrows: Record<Orientation, Readonly<Record<string, ShelfAction>>> = {
  horizontal: {
    ArrowLeft: { kind: 'move', by: -1 },
    ArrowRight: { kind: 'move', by: 1 },
    ArrowUp: NONE,
    ArrowDown: NONE,
  },
  vertical: {
    ArrowUp: { kind: 'move', by: -1 },
    ArrowDown: { kind: 'move', by: 1 },
  },
};

const repeatable: ReadonlySet<ShelfAction['kind']> = new Set(['type', 'move', 'section']);

function digitOf({ key, code }: KeyFacts): number | null {
  const digit = DIGIT.exec(key) ?? DIGIT.exec(code);
  return digit ? Number(digit[1]) : null;
}

function withPrimary(event: KeyFacts, platform: Platform): ShelfAction | null {
  if (event.shiftKey || event.altKey) return null;
  if (event.key === (platform === 'macos' ? 'Meta' : 'Control')) return { kind: 'number' };
  if (event.key === 'Backspace') return { kind: 'delete' };
  if (pressesLetter(event, PIN_LETTER)) return { kind: 'pin' };
  const digit = digitOf(event);
  return digit === null ? null : { kind: 'pasteNth', index: digit - 1 };
}

function named(event: KeyFacts, { orientation, focus }: KeyContext): ShelfAction | null {
  const { key, shiftKey, altKey, metaKey, ctrlKey } = event;
  if (metaKey || ctrlKey) return null;
  if (key === 'Alt') return shiftKey ? null : { kind: 'reveal' };
  if (altKey) return null;
  if (key === 'F6') return { kind: 'region', by: shiftKey ? -1 : 1 };
  if (key === 'Tab') return { kind: 'section', by: shiftKey ? -1 : 1 };
  if (key === 'Enter') return focus === 'button' ? null : { kind: 'paste', plain: shiftKey };
  if (!isBare(event)) return null;
  return key === 'Escape' ? { kind: 'escape' } : (arrows[orientation][key] ?? null);
}

function writes({ key, altKey, metaKey, ctrlKey }: KeyFacts, platform: Platform): boolean {
  if (key !== 'Dead' && [...key].length !== 1) return false;
  return platform === 'macos' ? !metaKey && !ctrlKey : !metaKey && altKey === ctrlKey;
}

function pressed(event: KeyFacts, context: KeyContext): ShelfAction | null {
  const { platform, focus } = context;
  if (writes(event, platform)) {
    const isTaken = focus === 'search' || (focus === 'button' && event.key === ' ');
    return isTaken ? null : { kind: 'type' };
  }
  return hasPrimaryModifier(event, platform) ? withPrimary(event, platform) : named(event, context);
}

export function actionFor(event: KeyFacts, context: KeyContext): ShelfAction | null {
  if (event.isComposing) return null;
  const action = pressed(event, context);
  return action && event.repeat && !repeatable.has(action.kind) ? NONE : action;
}
