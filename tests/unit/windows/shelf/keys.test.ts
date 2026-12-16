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
  hasQuery: false,
  isPreview: false,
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
  ['Shift Space on the list', press(' ', { shiftKey: true }), { kind: 'type' }, { focus: 'other' }],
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
    ['S', key('s'), { kind: 'assign' }],
    ['a held S', key('s', { repeat: true }), none],
    ['K', key('k'), { kind: 'queue' }],
    ['a held K', key('k', { repeat: true }), none],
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

describe('the list, the preview and the four kinds of focus', () => {
  const typed: ShelfAction = { kind: 'type' };
  const preview: ShelfAction = { kind: 'preview' };
  const paste: ShelfAction = { kind: 'paste', plain: false };
  const pastePlain: ShelfAction = { kind: 'paste', plain: true };
  const edit: ShelfAction = { kind: 'edit' };
  const pin: ShelfAction = { kind: 'pin' };
  const remove: ShelfAction = { kind: 'delete' };
  const copy: ShelfAction = { kind: 'copyText' };
  const escape: ShelfAction = { kind: 'escape' };
  const left: ShelfAction = { kind: 'move', by: -1 };
  const right: ShelfAction = { kind: 'move', by: 1 };
  const section: ShelfAction = { kind: 'section', by: 1 };
  const assign: ShelfAction = { kind: 'assign' };
  const queue: ShelfAction = { kind: 'queue' };
  const command = { metaKey: true };

  type Cell = ShelfAction | null;
  type Line = [
    name: string,
    event: KeyFacts,
    list: [emptySearch: Cell, searchWithText: Cell, button: Cell, other: Cell],
    preview: [search: Cell, button: Cell, other: Cell],
  ];

  const lines: Line[] = [
    ['Space', press(' '), [preview, null, null, preview], [preview, null, preview]],
    ['Enter', press('Enter'), [paste, paste, null, paste], [paste, null, paste]],
    [
      'Shift Enter',
      press('Enter', { shiftKey: true }),
      [pastePlain, pastePlain, null, pastePlain],
      [pastePlain, null, pastePlain],
    ],
    ['E', press('e'), [null, null, typed, typed], [edit, edit, edit]],
    [
      'E on a Cyrillic layout',
      press('у', { code: 'KeyE' }),
      [null, null, typed, typed],
      [edit, edit, edit],
    ],
    ['Shift E', press('E', { shiftKey: true }), [null, null, typed, typed], [none, none, none]],
    ['another letter', press('a'), [null, null, typed, typed], [none, none, none]],
    ['a dead key', press('Dead'), [null, null, typed, typed], [none, none, none]],
    ['Command E', press('e', command), [edit, edit, edit, edit], [edit, edit, edit]],
    ['Command P', press('p', command), [pin, pin, pin, pin], [pin, pin, pin]],
    [
      'Command Backspace',
      press('Backspace', command),
      [remove, remove, remove, remove],
      [remove, remove, remove],
    ],
    ['Command C', press('c', command), [null, null, null, null], [copy, copy, copy]],
    ['Command K', press('k', command), [queue, queue, queue, queue], [queue, queue, queue]],
    ['Command S', press('s', command), [assign, assign, assign, assign], [null, null, null]],
    ['Escape', press('Escape'), [escape, escape, escape, escape], [preview, preview, preview]],
    ['Tab', press('Tab'), [section, section, section, section], [null, null, null]],
    ['Left', press('ArrowLeft'), [left, left, left, left], [left, left, left]],
    ['Right', press('ArrowRight'), [right, right, right, right], [right, right, right]],
    ['Down', press('ArrowDown'), [none, none, none, none], [null, null, null]],
    ['a held Space', press(' ', { repeat: true }), [none, null, null, none], [none, null, none]],
    ['a held E', press('e', { repeat: true }), [null, null, typed, typed], [none, none, none]],
  ];

  it.each(lines)('%s', (_name, event, inList, inPreview) => {
    const at = (over: Partial<KeyContext>) => actionFor(event, context(over));
    expect([
      at({}),
      at({ hasQuery: true }),
      at({ focus: 'button' }),
      at({ focus: 'other' }),
    ]).toEqual(inList);
    const isPreview = true;
    expect([
      at({ isPreview, hasQuery: true }),
      at({ isPreview, focus: 'button' }),
      at({ isPreview, focus: 'other' }),
    ]).toEqual(inPreview);
  });

  it('goes to the next item with Right also in a preview beside a side dock', () => {
    const side = context({ orientation: 'vertical', isPreview: true });
    expect(actionFor(press('ArrowRight'), side)).toEqual(right);
    expect(actionFor(press('ArrowDown'), side)).toBeNull();
  });

  it('leaves every key to a text field and takes only a bare Escape', () => {
    for (const isPreview of [false, true]) {
      const field = context({ focus: 'field', isPreview });
      const taken = lines.filter(([, event]) => actionFor(event, field) !== null);
      expect(taken.map(([name]) => name)).toEqual(['Escape']);
      expect(actionFor(press('Escape'), field)).toEqual({ kind: 'leaveField' });
      expect(actionFor(press('F6'), field)).toBeNull();
      expect(actionFor(press('Alt', { altKey: true }), field)).toBeNull();
    }
  });
});
