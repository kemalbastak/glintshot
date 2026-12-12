import { describe, expect, it } from 'vitest';
import type { KeyLike, Platform } from '../../../src/annotation';
import {
  EDITOR_TOOLS,
  editorKey,
  type EditorKeyContext,
} from '../../../src/windows/editor/keyboard';

const toolKeys = {
  select: 'V',
  arrow: 'A',
  rect: 'R',
  ellipse: 'E',
  line: 'L',
  pen: 'P',
  text: 'T',
  highlighter: 'H',
  mosaic: 'M',
  step: 'N',
  image: 'I',
  crop: 'C',
};
const idle: EditorKeyContext = {
  cropping: false,
  textFocused: false,
  toolKeys,
  platform: 'macos',
};

const key = (value: string, over: Partial<KeyLike> = {}): KeyLike => ({
  key: value,
  code: '',
  shiftKey: false,
  altKey: false,
  metaKey: false,
  ctrlKey: false,
  ...over,
});

const withPrimary = (platform: Platform, value: string, over: Partial<KeyLike> = {}): KeyLike =>
  key(value, { metaKey: platform === 'macos', ctrlKey: platform === 'windows', ...over });

const commands: Array<[string, string, Partial<KeyLike>]> = [
  ['save', 's', {}],
  ['save-as', 'S', { shiftKey: true }],
  ['close', 'w', {}],
  ['zoom-in', '+', { shiftKey: true }],
  ['zoom-in', '=', {}],
  ['zoom-in', '=', { shiftKey: true, code: 'Digit0' }],
  ['zoom-out', '-', {}],
  ['zoom-fit', '0', {}],
  ['zoom-fit', 'à', { code: 'Digit0' }],
  ['zoom-actual', '1', {}],
];

describe('editor keys', () => {
  describe.each<Platform>(['macos', 'windows'])('on %s', (platform) => {
    const context = { ...idle, platform };
    const other = platform === 'macos' ? 'windows' : 'macos';

    it.each(commands)('%s on the primary modifier and "%s"', (kind, value, over) => {
      const pressed = withPrimary(platform, value, over);
      expect(editorKey(pressed, context)).toEqual({ kind });
      expect(editorKey(pressed, { ...context, textFocused: true })).toEqual({ kind });
      expect(editorKey({ ...pressed, altKey: true }, context)).toEqual({ kind: 'none' });
      expect(editorKey(withPrimary(other, value, over), context)).toEqual({ kind: 'none' });
    });

    it('has no command on Shift with the close key or an unshifted digit key', () => {
      const shifted: Array<Partial<KeyLike> & { key: string }> = [
        { key: 'W' },
        { key: '!', code: 'Digit1' },
        { key: ')', code: 'Digit0' },
      ];
      for (const { key: value, ...over } of shifted) {
        const pressed = withPrimary(platform, value, { ...over, shiftKey: true });
        expect(editorKey(pressed, context), value).toEqual({ kind: 'none' });
      }
    });

    it('leaves undo, redo and copy to a focused text field', () => {
      const cases: Array<[string, KeyLike]> = [
        ['undo', withPrimary(platform, 'z')],
        ['redo', withPrimary(platform, 'Z', { shiftKey: true })],
        ['copy', withPrimary(platform, 'c')],
      ];
      for (const [kind, pressed] of cases) {
        expect(editorKey(pressed, context), kind).toEqual({ kind });
        expect(editorKey(pressed, { ...context, textFocused: true }), kind).toEqual({
          kind: 'none',
        });
      }
    });
  });

  it('picks every tool by its key from the settings, without a modifier', () => {
    for (const tool of EDITOR_TOOLS) {
      expect(editorKey(key(toolKeys[tool]), idle)).toEqual({ kind: 'tool', tool });
      expect(editorKey(key(toolKeys[tool], { altKey: true }), idle)).toEqual({ kind: 'none' });
      expect(editorKey(key(toolKeys[tool]), { ...idle, textFocused: true })).toEqual({
        kind: 'none',
      });
    }
    const changed = { ...idle, toolKeys: { ...toolKeys, arrow: 'X' } };
    expect(editorKey(key('x'), changed)).toEqual({ kind: 'tool', tool: 'arrow' });
    expect(editorKey(key('a'), changed)).toEqual({ kind: 'none' });
  });

  it('deletes with Delete and Backspace, but never in a text field', () => {
    for (const name of ['Delete', 'Backspace']) {
      expect(editorKey(key(name), idle)).toEqual({ kind: 'delete' });
      expect(editorKey(key(name), { ...idle, textFocused: true })).toEqual({ kind: 'none' });
    }
  });

  it('applies and cancels a crop with Enter and Esc, which clears the selection elsewhere', () => {
    const cropping = { ...idle, cropping: true };
    expect(editorKey(key('Enter'), cropping)).toEqual({ kind: 'crop-apply' });
    expect(editorKey(key('Escape'), cropping)).toEqual({ kind: 'crop-cancel' });
    expect(editorKey(key('Enter', { shiftKey: true }), cropping)).toEqual({ kind: 'none' });
    expect(editorKey(key('Enter'), idle)).toEqual({ kind: 'none' });
    expect(editorKey(key('Escape'), idle)).toEqual({ kind: 'clear-selection' });
    expect(editorKey(key('Escape'), { ...idle, textFocused: true })).toEqual({ kind: 'none' });
  });
});
