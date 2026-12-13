import { describe, expect, it } from 'vitest';
import { toolForKey, type KeyLike } from '../../../src/annotation';
import type { CommandErrorView } from '../../../src/ipc/types';
import {
  recorderStep,
  type RecorderEvent,
  type RecorderState,
} from '../../../src/windows/settings/recorder';

type Held = Partial<Record<'shift' | 'alt' | 'meta' | 'ctrl', boolean>>;

const none = { shift: false, alt: false, meta: false, ctrl: false };
const idle: RecorderState = { kind: 'idle' };
const recording: RecorderState = { kind: 'recording', live: none };

function press(code: string, held: Held = {}, key = 'Unidentified'): KeyLike {
  const { shift = false, alt = false, meta = false, ctrl = false } = held;
  return { key, code, shiftKey: shift, altKey: alt, metaKey: meta, ctrlKey: ctrl };
}

const down = (event: KeyLike): RecorderEvent => ({ kind: 'key', event, down: true });
const up = (event: KeyLike): RecorderEvent => ({ kind: 'key', event, down: false });
const failed = (code: CommandErrorView['code']): CommandErrorView => ({
  code,
  messageKey: 'error.generic',
  params: { id: 'captureWindow' },
});
const saving = (accelerator: string | null): RecorderState => ({ kind: 'saving', accelerator });
const quiet = (state: RecorderState) => ({ state, effect: { kind: 'none' } });
const committed = (accelerator: string | null, acceptReserved = false) => ({
  state: saving(accelerator),
  effect: { kind: 'commit', accelerator, acceptReserved },
});

describe('recording a shortcut', () => {
  it('starts from every resting state but not while a change is being saved', () => {
    const resting: RecorderState[] = [
      idle,
      { kind: 'pending-warning', accelerator: 'Cmd+Shift+4' },
      { kind: 'error', ...failed('shortcut-in-use') },
    ];
    for (const state of resting) {
      expect(recorderStep(state, { kind: 'start' }, 'shortcut')).toEqual(quiet(recording));
    }
    expect(recorderStep(saving('Cmd+X'), { kind: 'start' }, 'shortcut')).toEqual(
      quiet(saving('Cmd+X')),
    );
  });

  it.each<[string, RecorderEvent, Held]>([
    ['⌘ down', down(press('MetaLeft', { meta: true })), { meta: true }],
    [
      '⌘⇧ down',
      down(press('ShiftRight', { meta: true, shift: true })),
      { meta: true, shift: true },
    ],
    ['⌃⌥ down', down(press('AltLeft', { ctrl: true, alt: true })), { ctrl: true, alt: true }],
    ['⇧ released', up(press('ShiftLeft', { meta: true })), { meta: true }],
    ['all released', up(press('MetaLeft')), {}],
    ['a letter released', up(press('KeyD', { meta: true })), { meta: true }],
    ['a key without a name', down(press('AudioVolumeUp', { meta: true })), { meta: true }],
    ['Caps Lock', down(press('CapsLock')), {}],
  ])('shows the held modifiers and commits nothing: %s', (_name, event, live) => {
    expect(recorderStep(recording, event, 'shortcut')).toEqual(
      quiet({ kind: 'recording', live: { ...none, ...live } }),
    );
  });

  it.each<[string, Held, string]>([
    ['KeyD', { meta: true, shift: true }, 'Cmd+Shift+D'],
    ['KeyZ', { ctrl: true, alt: true }, 'Ctrl+Alt+Z'],
    ['KeyA', { meta: true, ctrl: true, alt: true, shift: true }, 'Cmd+Ctrl+Alt+Shift+A'],
    ['Digit0', { alt: true }, 'Alt+0'],
    ['Digit9', { alt: true, shift: true }, 'Alt+Shift+9'],
    ['F1', { ctrl: true }, 'Ctrl+F1'],
    ['F24', { ctrl: true }, 'Ctrl+F24'],
    ['Space', { meta: true }, 'Cmd+Space'],
    ['Tab', { meta: true }, 'Cmd+Tab'],
    ['Enter', { meta: true }, 'Cmd+Enter'],
    ['Escape', { ctrl: true }, 'Ctrl+Esc'],
    ['Backspace', { meta: true }, 'Cmd+Backspace'],
    ['Delete', { ctrl: true, alt: true }, 'Ctrl+Alt+Delete'],
    ['PrintScreen', {}, 'PrintScreen'],
    ['ArrowUp', { alt: true }, 'Alt+Up'],
    ['ArrowDown', { alt: true }, 'Alt+Down'],
    ['ArrowLeft', { alt: true }, 'Alt+Left'],
    ['ArrowRight', { alt: true }, 'Alt+Right'],
    ['Comma', { meta: true }, 'Cmd+,'],
    ['Period', { meta: true }, 'Cmd+.'],
    ['Slash', { meta: true }, 'Cmd+/'],
    ['Minus', { meta: true }, 'Cmd+-'],
    ['Equal', { meta: true }, 'Cmd+='],
    ['BracketLeft', { meta: true }, 'Cmd+['],
    ['BracketRight', { meta: true }, 'Cmd+]'],
    ['Backslash', { meta: true }, 'Cmd+\\'],
    ['Semicolon', { meta: true }, 'Cmd+;'],
    ['Quote', { meta: true }, "Cmd+'"],
    ['Backquote', { meta: true }, 'Cmd+`'],
    ['KeyD', { shift: true }, 'Shift+D'],
    ['KeyD', {}, 'D'],
  ])('commits the physical key %s with %j as %s', (code, held, text) => {
    expect(recorderStep(recording, down(press(code, held, 'w')), 'shortcut')).toEqual(
      committed(text),
    );
  });

  it('Esc alone keeps the old shortcut and Backspace alone clears it', () => {
    expect(recorderStep(recording, down(press('Escape')), 'shortcut')).toEqual(quiet(idle));
    expect(recorderStep(recording, down(press('Backspace')), 'shortcut')).toEqual(committed(null));
  });

  it('cancel ends everything except a change that is being saved', () => {
    const states: RecorderState[] = [
      recording,
      { kind: 'pending-warning', accelerator: 'Cmd+Shift+4' },
      { kind: 'error', ...failed('shortcut-in-use') },
    ];
    for (const state of states) {
      expect(recorderStep(state, { kind: 'cancel' }, 'shortcut')).toEqual(quiet(idle));
    }
    expect(recorderStep(saving(null), { kind: 'cancel' }, 'shortcut')).toEqual(quiet(saving(null)));
  });

  it('a shortcut of Glintshot that is pressed meanwhile is a duplicate', () => {
    expect(recorderStep(recording, { kind: 'pressed', id: 'captureFull' }, 'shortcut')).toEqual(
      quiet({
        kind: 'error',
        code: 'shortcut-duplicate',
        messageKey: 'shortcuts.error.duplicate',
        params: { id: 'captureFull' },
      }),
    );
  });

  it('keys and pressed shortcuts mean nothing unless it is recording', () => {
    const states: RecorderState[] = [
      idle,
      saving('Cmd+X'),
      { kind: 'pending-warning', accelerator: 'Cmd+Shift+4' },
      { kind: 'error', ...failed('shortcut-in-use') },
    ];
    for (const state of states) {
      expect(recorderStep(state, down(press('KeyD', { meta: true })), 'shortcut')).toEqual(
        quiet(state),
      );
      expect(recorderStep(state, { kind: 'pressed', id: 'captureFull' }, 'shortcut')).toEqual(
        quiet(state),
      );
    }
  });

  it('a saved change ends the recording and a refused one is explained', () => {
    const step = (error: CommandErrorView | null) =>
      recorderStep(saving('Cmd+Shift+X'), { kind: 'result', error }, 'shortcut');
    expect(step(null)).toEqual(quiet(idle));
    const refused = failed('shortcut-in-use');
    expect(step(refused)).toEqual(quiet({ kind: 'error', ...refused }));
  });

  it('a system shortcut waits for "Use anyway"', () => {
    const { state } = recorderStep(
      saving('Cmd+Shift+4'),
      { kind: 'result', error: failed('shortcut-reserved') },
      'shortcut',
    );
    expect(state).toEqual({ kind: 'pending-warning', accelerator: 'Cmd+Shift+4' });
    expect(recorderStep(state, { kind: 'use-anyway' }, 'shortcut')).toEqual(
      committed('Cmd+Shift+4', true),
    );
  });

  it('"Use anyway" and a late result do nothing in another state', () => {
    for (const state of [idle, recording]) {
      expect(recorderStep(state, { kind: 'use-anyway' }, 'shortcut')).toEqual(quiet(state));
      const late: RecorderEvent = { kind: 'result', error: failed('shortcut-in-use') };
      expect(recorderStep(state, late, 'shortcut')).toEqual(quiet(state));
    }
  });
});

describe('recording a tool key', () => {
  it.each<[string, KeyLike, string]>([
    ['a letter', press('KeyQ', {}, 'q'), 'Q'],
    ['a digit', press('Digit7', {}, '7'), '7'],
    ['the typed letter of another layout', press('KeyQ', {}, 'a'), 'A'],
    ['the physical key of a layout without Latin letters', press('KeyQ', {}, 'й'), 'Q'],
    ['a shifted letter', press('KeyQ', { shift: true }, 'Q'), 'Shift+Q'],
    ['a letter with ⌘', press('KeyQ', { meta: true }, 'q'), 'Cmd+Q'],
    ['Space', press('Space', {}, ' '), 'Space'],
    ['an arrow', press('ArrowUp', {}, 'ArrowUp'), 'Up'],
    ['Backspace', press('Backspace', {}, 'Backspace'), 'Backspace'],
  ])('hands %s over for checking', (_name, event, text) => {
    expect(recorderStep(recording, down(event), 'tool')).toEqual(committed(text));
  });

  it.each<[string, KeyLike, string]>([
    ['& on AZERTY', press('Digit1', {}, '&'), '&'],
    ['é on AZERTY', press('Digit2', {}, 'é'), 'é'],
    [', on AZERTY', press('KeyM', {}, ','), ','],
    ['; on Dvorak', press('KeyZ', {}, ';'), ';'],
    ['٣ on an Arabic layout', press('Digit3', {}, '٣'), '٣'],
    ['a dead key on a digit', press('Digit6', {}, 'Dead'), 'Dead'],
  ])('hands %s over as typed, so that it is refused', (_name, event, text) => {
    expect(recorderStep(recording, down(event), 'tool')).toEqual(committed(text));
  });

  it('every key that can be stored selects the tool when it is pressed again', () => {
    const letters = [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'].map((letter) => `Key${letter}`);
    const digits = [...'0123456789'].flatMap((digit) => [`Digit${digit}`, `Numpad${digit}`]);
    const codes = [...letters, ...digits, 'Comma', 'Semicolon', 'Quote', 'Minus', 'IntlBackslash'];
    const ascii = Array.from({ length: 94 }, (_, i) => String.fromCharCode(0x21 + i));
    const typed = [...ascii, ...'éèçàùßñıİşğйфשض٣१', 'Dead', 'Unidentified', 'Process'];
    const storable = new Set<string>();
    for (const code of codes) {
      for (const name of typed) {
        const event = press(code, {}, name);
        const { effect } = recorderStep(recording, down(event), 'tool');
        const key = effect.kind === 'commit' ? effect.accelerator : null;
        if (key === null || !/^[0-9A-Za-z]$/.test(key)) continue;
        storable.add(key);
        const pressed = toolForKey(event, { rect: key }, false);
        expect(pressed, `${name} on ${code} stores ${key}`).toBe('rect');
      }
    }
    expect(storable.size).toBe(36);
  });

  it('Esc cancels', () => {
    expect(recorderStep(recording, down(press('Escape')), 'tool')).toEqual(quiet(idle));
  });

  it('a global shortcut is not a tool key', () => {
    expect(recorderStep(recording, { kind: 'pressed', id: 'captureArea' }, 'tool')).toEqual(
      quiet({
        kind: 'error',
        code: 'tool-key-invalid',
        messageKey: 'shortcuts.error.toolKey',
        params: {},
      }),
    );
  });
});
