import { describe, expect, it } from 'vitest';
import { acceleratorLabel, formatShortcut, heldLabel } from '../../../src/i18n/shortcuts';

describe('acceleratorLabel', () => {
  it.each([
    ['Cmd+Shift+D', '⌘⇧D', 'Win+Shift+D'],
    ['Ctrl+Shift+D', '⌃⇧D', 'Ctrl+Shift+D'],
    ['Alt+Shift+2', '⌥⇧2', 'Alt+Shift+2'],
    ['Alt+Cmd+V', '⌥⌘V', 'Win+Alt+V'],
    ['Cmd+Ctrl+Alt+Shift+A', '⌃⌥⌘⇧A', 'Ctrl+Win+Alt+Shift+A'],
    ['Cmd+,', '⌘,', 'Win+,'],
    ['Ctrl+F12', '⌃F12', 'Ctrl+F12'],
    ['Ctrl+Space', '⌃Space', 'Ctrl+Space'],
    ['cmd + shift + d', '⌘⇧D', 'Win+Shift+D'],
    ['command+option+escape', '⌥⌘Esc', 'Win+Alt+Esc'],
    ['CmdOrCtrl+Return', '⌘Enter', 'Win+Enter'],
    ['control+Del', '⌃Delete', 'Ctrl+Delete'],
    ['super+opt+printscreen', '⌥⌘PrintScreen', 'Win+Alt+PrintScreen'],
    ['meta+backspace', '⌘Backspace', 'Win+Backspace'],
    ['win+comma', '⌘,', 'Win+,'],
    ['Alt+Up', '⌥↑', 'Alt+↑'],
    ['Alt+arrowdown', '⌥↓', 'Alt+↓'],
    ['Alt+Left', '⌥←', 'Alt+←'],
    ['Alt+Right', '⌥→', 'Alt+→'],
    ['Ctrl+f5', '⌃F5', 'Ctrl+F5'],
    ['PrintScreen', 'PrintScreen', 'PrintScreen'],
  ])('shows %s as the tray does', (stored, mac, windows) => {
    expect(acceleratorLabel(stored, 'macos')).toBe(mac);
    expect(acceleratorLabel(stored, 'windows')).toBe(windows);
  });

  it('names the held modifiers alone', () => {
    const held = { shift: true, alt: false, meta: true, ctrl: false };
    expect(heldLabel(held, 'macos')).toBe('⌘⇧');
    expect(heldLabel(held, 'windows')).toBe('Win+Shift');
    expect(heldLabel({ ...held, shift: false, meta: false }, 'macos')).toBe('');
  });
});

describe('formatShortcut', () => {
  it('joins macOS symbols without separators in the given order', () => {
    expect(formatShortcut(['mod', 'shift', 'D'], 'macos')).toBe('⌘⇧D');
    expect(formatShortcut(['alt', 'shift', '2'], 'macos')).toBe('⌥⇧2');
    expect(formatShortcut(['ctrl', 'comma'], 'macos')).toBe('⌃,');
    expect(formatShortcut(['mod', 'Z'], 'macos')).toBe('⌘Z');
  });

  it('joins Windows names with plus signs', () => {
    expect(formatShortcut(['mod', 'shift', 'D'], 'windows')).toBe('Ctrl+Shift+D');
    expect(formatShortcut(['ctrl', 'alt', 'space'], 'windows')).toBe('Ctrl+Alt+Space');
    expect(formatShortcut(['mod', 'comma'], 'windows')).toBe('Ctrl+,');
  });

  it('names the key that deletes an item', () => {
    expect(formatShortcut(['mod', 'backspace'], 'macos')).toBe('⌘⌫');
    expect(formatShortcut(['mod', 'backspace'], 'windows')).toBe('Ctrl+Backspace');
  });

  it('names single keys the same way on both platforms', () => {
    expect(formatShortcut(['enter'], 'macos')).toBe('Enter');
    expect(formatShortcut(['esc'], 'windows')).toBe('Esc');
    expect(formatShortcut(['F5'], 'macos')).toBe('F5');
  });

  it('returns an empty string for no keys', () => {
    expect(formatShortcut([], 'macos')).toBe('');
  });
});
