import { describe, expect, it } from 'vitest';
import { resolveLocale } from '../../../src/i18n';

describe('resolveLocale', () => {
  it.each([
    ['tr-TR', 'tr'],
    ['tr', 'tr'],
    ['en-GB', 'en'],
    ['de-DE', 'en'],
    ['zz', 'en'],
    [null, 'en'],
    [undefined, 'en'],
    ['', 'en'],
    ['TR_tr', 'tr'],
    ['  tr-Latn-TR ', 'tr'],
    ['EN', 'en'],
    ['tre', 'en'],
  ] as const)('%s resolves to %s', (tag, expected) => {
    expect(resolveLocale(tag)).toBe(expected);
  });
});
