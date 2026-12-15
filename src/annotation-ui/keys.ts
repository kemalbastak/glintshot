import type { KeyLike, Modifiers, Platform } from '../annotation';

export const UNDO_LETTER = 'Z';
export const COPY_LETTER = 'C';

export const printableAscii = /^[\x21-\x7e]$/;

export function hasPrimaryModifier(e: KeyLike, platform: Platform): boolean {
  return platform === 'macos' ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
}

export function pressesLetter(e: KeyLike, letter: string): boolean {
  if (!printableAscii.test(e.key)) return e.code === `Key${letter}`;
  return e.key.localeCompare(letter, 'en', { sensitivity: 'base' }) === 0;
}

export function isBare(e: KeyLike): boolean {
  return !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey;
}

export function isDelete(e: KeyLike): boolean {
  return (e.key === 'Delete' || e.key === 'Backspace') && isBare(e);
}

export function isCopy(e: KeyLike, platform: Platform): boolean {
  return (
    hasPrimaryModifier(e, platform) && !e.shiftKey && !e.altKey && pressesLetter(e, COPY_LETTER)
  );
}

export function modifiers(input: Omit<KeyLike, 'key' | 'code'>): Modifiers {
  return {
    shift: input.shiftKey,
    alt: input.altKey,
    meta: input.metaKey,
    ctrl: input.ctrlKey,
  };
}

type Field = HTMLInputElement | HTMLTextAreaElement;

export function isField(target: EventTarget | null): target is Field {
  return target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement;
}

export function isSlider(target: EventTarget | null): boolean {
  return isField(target) && target.type === 'range';
}

export function isTextField(target: EventTarget | null): boolean {
  return isField(target) && !isSlider(target);
}

export function activatesButton(event: KeyboardEvent): boolean {
  return (
    (event.key === 'Enter' || event.key === ' ') &&
    event.target instanceof Element &&
    event.target.closest('button') !== null
  );
}
