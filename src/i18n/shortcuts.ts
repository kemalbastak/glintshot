import type { Platform } from '../ipc/types';

type Letter =
  | 'A'
  | 'B'
  | 'C'
  | 'D'
  | 'E'
  | 'F'
  | 'G'
  | 'H'
  | 'I'
  | 'J'
  | 'K'
  | 'L'
  | 'M'
  | 'N'
  | 'O'
  | 'P'
  | 'Q'
  | 'R'
  | 'S'
  | 'T'
  | 'U'
  | 'V'
  | 'W'
  | 'X'
  | 'Y'
  | 'Z';
type Digit = '0' | '1' | '2' | '3' | '4' | '5' | '6' | '7' | '8' | '9';
type FunctionKey = `F${1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12}`;
export type ModifierKey = 'mod' | 'ctrl' | 'alt' | 'shift';
export type NamedKey = 'enter' | 'esc' | 'space' | 'comma';
export type ShortcutKey = ModifierKey | NamedKey | Letter | Digit | FunctionKey;

const macSymbols: Record<ModifierKey | NamedKey, string> = {
  mod: '⌘',
  ctrl: '⌃',
  alt: '⌥',
  shift: '⇧',
  enter: 'Enter',
  esc: 'Esc',
  space: 'Space',
  comma: ',',
};

const windowsNames: Record<ModifierKey | NamedKey, string> = {
  mod: 'Ctrl',
  ctrl: 'Ctrl',
  alt: 'Alt',
  shift: 'Shift',
  enter: 'Enter',
  esc: 'Esc',
  space: 'Space',
  comma: ',',
};

function isNamed(key: ShortcutKey): key is ModifierKey | NamedKey {
  return Object.hasOwn(macSymbols, key);
}

export function formatShortcut(keys: readonly ShortcutKey[], p: Platform): string {
  const names = p === 'macos' ? macSymbols : windowsNames;
  const parts = keys.map((key) => (isNamed(key) ? names[key] : key));
  return parts.join(p === 'macos' ? '' : '+');
}
