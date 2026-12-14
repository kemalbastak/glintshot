// @vitest-environment node
import { describe, expect, it } from 'vitest';
import type { Platform } from '../../../../src/ipc/types';
import {
  actionFor,
  type KeyContext,
  type KeyFacts,
  type ShelfAction,
} from '../../../../src/windows/shelf/keys';

const press = (key: string, over: Partial<KeyFacts> = {}): KeyFacts => ({
  key,
  code: '',
  shiftKey: false,
  altKey: false,
  metaKey: false,
  ctrlKey: false,
  isComposing: false,
  repeat: false,
  ...over,
});

const context = (over: Partial<KeyContext> = {}): KeyContext => ({
  platform: 'macos',
  orientation: 'horizontal',
  focus: 'search',
  ...over,
});

const primary = (platform: Platform): Partial<KeyFacts> =>
  platform === 'macos' ? { metaKey: true } : { ctrlKey: true };
const foreign = (platform: Platform): Partial<KeyFacts> =>
  platform === 'macos' ? { ctrlKey: true } : { metaKey: true };

const none: ShelfAction = { kind: 'none' };

type Row = [name: string, event: KeyFacts, action: ShelfAction | null, over?: Partial<KeyContext>];

const bare: Row[] = [
  ['Enter', press('Enter'), { kind: 'paste', plain: false }],
  ['Shift Enter', press('Enter', { shiftKey: true }), { kind: 'paste', plain: true }],
  ['Right', press('ArrowRight'), { kind: 'move', by: 1 }],
  ['Left', press('ArrowLeft'), { kind: 'move', by: -1 }],
  ['Down between cards', press('ArrowDown'), none],
  ['Up between cards', press('ArrowUp'), none],
  ['Down between rows', press('ArrowDown'), { kind: 'move', by: 1 }, { orientation: 'vertical' }],
  ['Up between rows', press('ArrowUp'), { kind: 'move', by: -1 }, { orientation: 'vertical' }],
  ['Left between rows', press('ArrowLeft'), null, { orientation: 'vertical' }],
  ['Tab', press('Tab'), { kind: 'section', by: 1 }],
  ['Shift Tab', press('Tab', { shiftKey: true }), { kind: 'section', by: -1 }],
  ['Escape', press('Escape'), { kind: 'escape' }],
  ['F6', press('F6'), { kind: 'region', by: 1 }],
  [
    'Shift F6 on a button',
    press('F6', { shiftKey: true }),
    { kind: 'region', by: -1 },
    { focus: 'button' },
  ],
  ['Alt', press('Alt', { altKey: true }), { kind: 'reveal' }],
  ['a held arrow', press('ArrowRight', { repeat: true }), { kind: 'move', by: 1 }],
  ['a caret jump', press('ArrowLeft', { altKey: true }), null],
  ['a text selection', press('ArrowLeft', { shiftKey: true }), null],
  ['Alt with Shift', press('Alt', { altKey: true, shiftKey: true }), null],
  ['a held Enter', press('Enter', { repeat: true }), none],
  ['a held Escape', press('Escape', { repeat: true }), none],
  ['a held Alt', press('Alt', { altKey: true, repeat: true }), none],
  ['Enter on a button', press('Enter'), null, { focus: 'button' }],
  ['Space on a button', press(' '), null, { focus: 'button' }],
  ['Space on the list', press(' '), { kind: 'type' }, { focus: 'other' }],
  ['a character on a button', press('a'), { kind: 'type' }, { focus: 'button' }],
  ['a dead key on the list', press('Dead'), { kind: 'type' }, { focus: 'other' }],
  ['a capital on the list', press('Ş', { shiftKey: true }), { kind: 'type' }, { focus: 'other' }],
  ['a character in the search', press('a'), null],
  ['a function key', press('F2'), null, { focus: 'other' }],
];

const withPrimary = (platform: Platform): Row[] => {
  const held = primary(platform);
  const key = (name: string, over: Partial<KeyFacts> = {}) => press(name, { ...held, ...over });
  return [
    ['P', key('p'), { kind: 'pin' }],
    ['P on a Cyrillic layout', key('з', { code: 'KeyP' }), { kind: 'pin' }],
    ['Backspace', key('Backspace'), { kind: 'delete' }],
    ['1', key('1'), { kind: 'pasteNth', index: 0 }],
    ['9', key('9'), { kind: 'pasteNth', index: 8 }],
    ['1 on a French layout', key('&', { code: 'Digit1' }), { kind: 'pasteNth', index: 0 }],
    ['0', key('0', { code: 'Digit0' }), null],
    ['a held Backspace', key('Backspace', { repeat: true }), none],
    ['a held P', key('p', { repeat: true }), none],
    ['a held digit', key('1', { repeat: true }), none],
    ['the modifier alone', key(platform === 'macos' ? 'Meta' : 'Control'), { kind: 'number' }],
    ['P and Shift', key('p', { shiftKey: true }), null],
    ['Backspace and Alt', key('Backspace', { altKey: true }), null],
    ['1 and Shift', key('1', { shiftKey: true }), null],
    ['Enter', key('Enter'), null],
    ['Tab', key('Tab'), null],
    ['Escape', key('Escape'), null],
    ['Right', key('ArrowRight'), null],
    ['C on the list', key('c'), null, { focus: 'other' }],
    ['P with the other modifier', press('p', { code: 'KeyP', ...foreign(platform) }), null],
    ['Backspace with the other modifier', press('Backspace', foreign(platform)), null],
    ['1 with the other modifier', press('1', foreign(platform)), null],
    [
      'the other modifier alone',
      press(platform === 'macos' ? 'Control' : 'Meta', foreign(platform)),
      null,
    ],
  ];
};

describe.each(['macos', 'windows'] as const)('shelf keys on %s', (platform) => {
  it.each(bare)('%s', (_name, event, action, over) => {
    expect(actionFor(event, context({ platform, ...over }))).toEqual(action);
  });

  it.each(withPrimary(platform))('primary modifier and %s', (_name, event, action, over) => {
    expect(actionFor(event, context({ platform, ...over }))).toEqual(action);
  });

  it('does nothing while a character is being composed', () => {
    const acting = [...bare, ...withPrimary(platform)].filter(
      ([, event, , over]) =>
        actionFor({ ...event, isComposing: true }, context({ platform, ...over })) !== null,
    );
    expect(acting).toEqual([]);
  });
});

describe('characters that need modifiers', () => {
  const list = (platform: Platform) => context({ platform, focus: 'other' });

  it('goes to the search with Option on macOS and with AltGr on Windows', () => {
    const option = press('@', { altKey: true });
    const altGr = press('@', { altKey: true, ctrlKey: true });
    expect(actionFor(option, list('macos'))).toEqual({ kind: 'type' });
    expect(actionFor(altGr, list('windows'))).toEqual({ kind: 'type' });
    expect(actionFor(option, list('windows'))).toBeNull();
    expect(actionFor(altGr, list('macos'))).toBeNull();
  });
});
