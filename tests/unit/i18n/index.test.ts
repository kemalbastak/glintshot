import { afterEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n } from '../../../src/i18n';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('createAppI18n', () => {
  it('uses the composition api with the requested locale', () => {
    const i18n = createAppI18n('tr');
    expect(i18n.mode).toBe('composition');
    expect(i18n.global.locale.value).toBe('tr');
    expect(i18n.global.fallbackLocale.value).toBe('en');
    expect(i18n.global.t('tray.quit')).toBe("Glintshot'tan çık");
  });

  it('resolves flat keys that are also prefixes of other keys', () => {
    const { t, te } = createAppI18n('en').global;
    expect(te('settings.general')).toBe(true);
    expect(te('settings.general.afterCapture')).toBe(true);
    expect(t('settings.general')).toBe('General');
    expect(t('settings.general.afterCapture')).toBe('After capture');
    expect(te('settings')).toBe(false);
  });

  it('falls back to English when the active catalog lacks a key', () => {
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const i18n = createAppI18n('tr');
    i18n.global.setLocaleMessage('tr', {} as never);
    expect(i18n.global.t('tray.quit')).toBe('Quit Glintshot');
  });

  it('warns about missing keys in development', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    expect(createAppI18n('en').global.t('missing.key')).toBe('missing.key');
    expect(warn).toHaveBeenCalled();
  });

  it('switches locale at runtime', () => {
    const i18n = createAppI18n('en');
    i18n.global.locale.value = 'tr';
    expect(i18n.global.t('action.copy')).toBe('Kopyala');
  });
});
