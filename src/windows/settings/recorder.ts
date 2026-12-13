import type { KeyLike, Modifiers } from '../../annotation';
import { isBare, modifiers, printableAscii } from '../../annotation-ui/keys';
import type { CommandErrorView, ShortcutName } from '../../ipc/types';

export type RecorderState =
  | { kind: 'idle' }
  | { kind: 'recording'; live: Modifiers }
  | { kind: 'saving'; accelerator: string | null }
  | { kind: 'pending-warning'; accelerator: string }
  | ({ kind: 'error' } & CommandErrorView);
export type RecorderEvent =
  | { kind: 'start' }
  | { kind: 'key'; event: KeyLike; down: boolean }
  | { kind: 'pressed'; id: ShortcutName }
  | { kind: 'cancel' }
  | { kind: 'use-anyway' }
  | { kind: 'result'; error: CommandErrorView | null };
export type RecorderEffect =
  { kind: 'none' } | { kind: 'commit'; accelerator: string | null; acceptReserved: boolean };
export type RecorderTarget = 'shortcut' | 'tool';
export interface RecorderStep {
  state: RecorderState;
  effect: RecorderEffect;
}

const NOT_HELD: Modifiers = { shift: false, alt: false, meta: false, ctrl: false };
const digit = /^[0-9]$/;
const functionKey = /^F([1-9]|1[0-9]|2[0-4])$/;
const letterOrDigit = /^(?:Key(?=[A-Z]$)|Digit(?=[0-9]$))/;
const otherKeys: Readonly<Record<string, string>> = {
  Space: 'Space',
  Escape: 'Esc',
  Tab: 'Tab',
  Enter: 'Enter',
  Backspace: 'Backspace',
  Delete: 'Delete',
  PrintScreen: 'PrintScreen',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Comma: ',',
  Period: '.',
  Slash: '/',
  Minus: '-',
  Equal: '=',
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Semicolon: ';',
  Quote: "'",
  Backquote: '`',
};

function physicalKey(code: string): string | null {
  if (letterOrDigit.test(code)) return code.replace(letterOrDigit, '');
  if (functionKey.test(code)) return code;
  return (Object.hasOwn(otherKeys, code) && otherKeys[code]) || null;
}

function typedKey({ key, code }: KeyLike): string | null {
  if (printableAscii.test(key)) return key.toLocaleUpperCase('en');
  const physical = physicalKey(code);
  return physical !== null && digit.test(physical) ? key : physical;
}

function withModifiers({ meta, ctrl, alt, shift }: Modifiers, key: string): string {
  const held = [meta && 'Cmd', ctrl && 'Ctrl', alt && 'Alt', shift && 'Shift'];
  return [...held.filter(Boolean), key].join('+');
}

const quiet = (state: RecorderState): RecorderStep => ({ state, effect: { kind: 'none' } });

function commit(accelerator: string | null, acceptReserved = false): RecorderStep {
  return {
    state: { kind: 'saving', accelerator },
    effect: { kind: 'commit', accelerator, acceptReserved },
  };
}

function keyStep(event: KeyLike, down: boolean, target: RecorderTarget): RecorderStep {
  const live = modifiers(event);
  const key = target === 'tool' ? typedKey(event) : physicalKey(event.code);
  if (!down || key === null) return quiet({ kind: 'recording', live });
  if (isBare(event) && event.code === 'Escape') return quiet({ kind: 'idle' });
  if (isBare(event) && event.code === 'Backspace' && target === 'shortcut') return commit(null);
  return commit(withModifiers(live, key));
}

function pressedStep(id: ShortcutName, target: RecorderTarget): RecorderStep {
  return quiet(
    target === 'tool'
      ? {
          kind: 'error',
          code: 'tool-key-invalid',
          messageKey: 'shortcuts.error.toolKey',
          params: {},
        }
      : {
          kind: 'error',
          code: 'shortcut-duplicate',
          messageKey: 'shortcuts.error.duplicate',
          params: { id },
        },
  );
}

function resultStep(accelerator: string | null, error: CommandErrorView | null): RecorderStep {
  if (!error) return quiet({ kind: 'idle' });
  if (error.code === 'shortcut-reserved' && accelerator !== null) {
    return quiet({ kind: 'pending-warning', accelerator });
  }
  return quiet({ kind: 'error', ...error });
}

export function recorderStep(
  s: RecorderState,
  e: RecorderEvent,
  target: RecorderTarget,
): RecorderStep {
  if (s.kind === 'saving') {
    return e.kind === 'result' ? resultStep(s.accelerator, e.error) : quiet(s);
  }
  if (e.kind === 'start') return quiet({ kind: 'recording', live: NOT_HELD });
  if (e.kind === 'cancel') return quiet({ kind: 'idle' });
  if (e.kind === 'use-anyway' && s.kind === 'pending-warning') return commit(s.accelerator, true);
  if (s.kind !== 'recording') return quiet(s);
  if (e.kind === 'key') return keyStep(e.event, e.down, target);
  if (e.kind === 'pressed') return pressedStep(e.id, target);
  return quiet(s);
}
