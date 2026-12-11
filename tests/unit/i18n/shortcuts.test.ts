import { describe, expect, it } from 'vitest';
import { formatShortcut } from '../../../src/i18n/shortcuts';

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

  it('names single keys the same way on both platforms', () => {
    expect(formatShortcut(['enter'], 'macos')).toBe('Enter');
    expect(formatShortcut(['esc'], 'windows')).toBe('Esc');
    expect(formatShortcut(['F5'], 'macos')).toBe('F5');
  });

  it('returns an empty string for no keys', () => {
    expect(formatShortcut([], 'macos')).toBe('');
  });
});
