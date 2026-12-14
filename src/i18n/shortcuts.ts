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
export type NamedKey = 'enter' | 'esc' | 'space' | 'comma' | 'backspace';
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
  backspace: '⌫',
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
  backspace: 'Backspace',
};

function isNamed(key: ShortcutKey): key is ModifierKey | NamedKey {
  return Object.hasOwn(macSymbols, key);
}

type HeldKey = 'meta' | 'ctrl' | 'alt' | 'shift';
export type HeldKeys = Readonly<Record<HeldKey, boolean>>;

const heldNames: Record<Platform, ReadonlyArray<readonly [HeldKey, string]>> = {
  macos: [
    ['ctrl', '⌃'],
    ['alt', '⌥'],
    ['meta', '⌘'],
    ['shift', '⇧'],
  ],
  windows: [
    ['ctrl', 'Ctrl'],
    ['meta', 'Win'],
    ['alt', 'Alt'],
    ['shift', 'Shift'],
  ],
};

const modifierSpellings: ReadonlyArray<readonly [HeldKey, RegExp]> = [
  ['meta', /^(cmd|command|super|meta|win|cmdorctrl|commandorcontrol)$/i],
  ['ctrl', /^(ctrl|control)$/i],
  ['alt', /^(alt|option|opt)$/i],
  ['shift', /^shift$/i],
];

const keySpellings: ReadonlyArray<readonly [string, RegExp]> = [
  [',', /^comma$/i],
  ['Space', /^space$/i],
  ['Esc', /^esc(ape)?$/i],
  ['Tab', /^tab$/i],
  ['Enter', /^(enter|return)$/i],
  ['Backspace', /^backspace$/i],
  ['Delete', /^del(ete)?$/i],
  ['PrintScreen', /^printscreen$/i],
  ['↑', /^(arrow)?up$/i],
  ['↓', /^(arrow)?down$/i],
  ['←', /^(arrow)?left$/i],
  ['→', /^(arrow)?right$/i],
];

const separator = (p: Platform): string => (p === 'macos' ? '' : '+');

function heldParts(held: HeldKeys, p: Platform): string[] {
  return heldNames[p].filter(([key]) => held[key]).map(([, name]) => name);
}

export function heldLabel(held: HeldKeys, p: Platform): string {
  return heldParts(held, p).join(separator(p));
}

export function acceleratorLabel(stored: string, p: Platform): string {
  const tokens = stored.split('+').map((token) => token.trim());
  const spelled = (pattern: RegExp): boolean => tokens.some((token) => pattern.test(token));
  const held = Object.fromEntries(
    modifierSpellings.map(([key, pattern]) => [key, spelled(pattern)]),
  ) as HeldKeys;
  const key = tokens.find((token) => !modifierSpellings.some(([, name]) => name.test(token))) ?? '';
  const known = keySpellings.find(([, pattern]) => pattern.test(key));
  return [...heldParts(held, p), known?.[0] ?? key.toLocaleUpperCase('en')].join(separator(p));
}

export function formatShortcut(keys: readonly ShortcutKey[], p: Platform): string {
  const names = p === 'macos' ? macSymbols : windowsNames;
  const parts = keys.map((key) => (isNamed(key) ? names[key] : key));
  return parts.join(separator(p));
}
