import { describe, expect, it } from 'vitest';
import { isRedo, isUndo, toolForKey } from '../../../src/annotation/keymap';
import type { KeyLike } from '../../../src/annotation/keymap';
import type { ToolId } from '../../../src/annotation/types';

const keys: Record<ToolId, string> = {
  arrow: 'A',
  rect: 'R',
  ellipse: 'E',
  line: 'L',
  pen: 'P',
  highlighter: 'H',
  mosaic: 'M',
  text: 'T',
  step: 'N',
  select: 'V',
  image: 'I',
  crop: 'C',
};

function key(k: string, code: string, mods: Partial<KeyLike> = {}): KeyLike {
  return { key: k, code, shiftKey: false, altKey: false, metaKey: false, ctrlKey: false, ...mods };
}

describe('keymap', () => {
  it('tool-keys-and-textarea-focus', () => {
    for (const [tool, letter] of Object.entries(keys)) {
      const lower = String.fromCharCode(letter.charCodeAt(0) + 32);
      expect(toolForKey(key(lower, `Key${letter}`), keys, false)).toBe(tool);
      expect(toolForKey(key(letter, `Key${letter}`), keys, false)).toBe(tool);
      expect(toolForKey(key(lower, `Key${letter}`), keys, true)).toBeNull();
    }
    expect(toolForKey(key('q', 'KeyQ'), keys, false)).toBeNull();
    expect(toolForKey(key('1', 'Digit1'), keys, false)).toBeNull();
  });

  it('ignores tools without a key', () => {
    const some = { rect: 'R', crop: undefined };
    expect(toolForKey(key('c', 'KeyC'), some, false)).toBeNull();
    expect(toolForKey(key('r', 'KeyR'), some, false)).toBe('rect');
  });

  it('modified letters are not tool keys', () => {
    expect(toolForKey(key('r', 'KeyR', { metaKey: true }), keys, false)).toBeNull();
    expect(toolForKey(key('r', 'KeyR', { ctrlKey: true }), keys, false)).toBeNull();
    expect(toolForKey(key('r', 'KeyR', { altKey: true }), keys, false)).toBeNull();
    expect(toolForKey(key('R', 'KeyR', { shiftKey: true }), keys, false)).toBeNull();
  });

  it('falls back to the physical key on non-Latin layouts', () => {
    expect(toolForKey(key('к', 'KeyR'), keys, false)).toBe('rect');
    expect(toolForKey(key('a', 'KeyQ'), keys, false)).toBe('arrow');
  });

  it('undo and redo on macOS', () => {
    expect(isUndo(key('z', 'KeyZ', { metaKey: true }), 'macos')).toBe(true);
    expect(isUndo(key('z', 'KeyZ', { ctrlKey: true }), 'macos')).toBe(false);
    expect(isUndo(key('Z', 'KeyZ', { metaKey: true, shiftKey: true }), 'macos')).toBe(false);
    expect(isRedo(key('Z', 'KeyZ', { metaKey: true, shiftKey: true }), 'macos')).toBe(true);
    expect(isRedo(key('y', 'KeyY', { ctrlKey: true }), 'macos')).toBe(false);
    expect(isUndo(key('z', 'KeyZ'), 'macos')).toBe(false);
  });

  it('undo and redo on Windows', () => {
    expect(isUndo(key('z', 'KeyZ', { ctrlKey: true }), 'windows')).toBe(true);
    expect(isUndo(key('z', 'KeyZ', { metaKey: true }), 'windows')).toBe(false);
    expect(isRedo(key('y', 'KeyY', { ctrlKey: true }), 'windows')).toBe(true);
    expect(isRedo(key('Z', 'KeyZ', { ctrlKey: true, shiftKey: true }), 'windows')).toBe(true);
    expect(isRedo(key('z', 'KeyZ', { ctrlKey: true }), 'windows')).toBe(false);
    expect(isUndo(key('z', 'KeyZ', { ctrlKey: true, altKey: true }), 'windows')).toBe(false);
  });
});
