import { COPY_LETTER, hasPrimaryModifier, isBare, pressesLetter } from '../../annotation-ui/keys';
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
  focus: 'search' | 'field' | 'button' | 'other';
  hasQuery: boolean;
  isPreview: boolean;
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
  | { kind: 'preview' }
  | { kind: 'edit' }
  | { kind: 'copyText' }
  | { kind: 'leaveField' }
  | { kind: 'number' }
  | { kind: 'escape' }
  | { kind: 'close' }
  | { kind: 'none' };

const NONE: ShelfAction = { kind: 'none' };
const PREVIEW: ShelfAction = { kind: 'preview' };
const PIN_LETTER = 'P';
const EDIT_LETTER = 'E';
const DIGIT = /^(?:Digit)?([1-9])$/;

type Keys = Readonly<Record<string, ShelfAction>>;

const sideways: Keys = {
  ArrowLeft: { kind: 'move', by: -1 },
  ArrowRight: { kind: 'move', by: 1 },
};
const arrows: Record<Orientation, Keys> = {
  horizontal: { ...sideways, ArrowUp: NONE, ArrowDown: NONE },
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

function withPrimary(event: KeyFacts, { platform, isPreview }: KeyContext): ShelfAction | null {
  if (event.shiftKey || event.altKey) return null;
  if (event.key === (platform === 'macos' ? 'Meta' : 'Control')) return { kind: 'number' };
  if (event.key === 'Backspace') return { kind: 'delete' };
  if (pressesLetter(event, PIN_LETTER)) return { kind: 'pin' };
  if (pressesLetter(event, EDIT_LETTER)) return { kind: 'edit' };
  if (isPreview && pressesLetter(event, COPY_LETTER)) return { kind: 'copyText' };
  const digit = digitOf(event);
  return digit === null ? null : { kind: 'pasteNth', index: digit - 1 };
}

function named(event: KeyFacts, { orientation, focus, isPreview }: KeyContext): ShelfAction | null {
  const { key, shiftKey, altKey, metaKey, ctrlKey } = event;
  if (metaKey || ctrlKey) return null;
  if (key === 'Alt') return shiftKey ? null : { kind: 'reveal' };
  if (altKey) return null;
  if (key === 'F6') return { kind: 'region', by: shiftKey ? -1 : 1 };
  if (key === 'Tab') return isPreview ? null : { kind: 'section', by: shiftKey ? -1 : 1 };
  if (key === 'Enter') return focus === 'button' ? null : { kind: 'paste', plain: shiftKey };
  if (!isBare(event)) return null;
  if (key === 'Escape') return isPreview ? PREVIEW : { kind: 'escape' };
  return (isPreview ? sideways : arrows[orientation])[key] ?? null;
}

function writes({ key, altKey, metaKey, ctrlKey }: KeyFacts, platform: Platform): boolean {
  if (key !== 'Dead' && [...key].length !== 1) return false;
  return platform === 'macos' ? !metaKey && !ctrlKey : !metaKey && altKey === ctrlKey;
}

function written(event: KeyFacts, { focus, hasQuery, isPreview }: KeyContext): ShelfAction | null {
  if (event.key === ' ' && focus === 'button') return null;
  if (isPreview) {
    if (!isBare(event)) return NONE;
    if (event.key === ' ') return PREVIEW;
    return pressesLetter(event, EDIT_LETTER) ? { kind: 'edit' } : NONE;
  }
  const isTyping = focus === 'search';
  if (event.key === ' ' && isBare(event) && !(isTyping && hasQuery)) return PREVIEW;
  return isTyping ? null : { kind: 'type' };
}

function pressed(event: KeyFacts, context: KeyContext): ShelfAction | null {
  const { platform, focus } = context;
  if (focus === 'field') {
    return event.key === 'Escape' && isBare(event) ? { kind: 'leaveField' } : null;
  }
  if (writes(event, platform)) return written(event, context);
  return hasPrimaryModifier(event, platform) ? withPrimary(event, context) : named(event, context);
}

export function actionFor(event: KeyFacts, context: KeyContext): ShelfAction | null {
  if (event.isComposing) return null;
  const action = pressed(event, context);
  return action && event.repeat && !repeatable.has(action.kind) ? NONE : action;
}
