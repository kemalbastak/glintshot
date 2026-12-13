import { createI18n, type I18n } from 'vue-i18n';
import en from '../locales/en.json';
import tr from '../locales/tr.json';

export type AppLocale = 'en' | 'tr';
export type MessageSchema = typeof en;
type NoFormats = Record<string, never>;
export type AppI18n = I18n<
  { en: MessageSchema; tr: MessageSchema },
  NoFormats,
  NoFormats,
  AppLocale,
  false
>;

export const SUPPORTED_LOCALES: readonly AppLocale[] = ['en', 'tr'];

export function asciiLower(text: string): string {
  return text.replace(/[A-Z]/g, (c) => String.fromCharCode(c.charCodeAt(0) + 32));
}

function supported(tag: string): AppLocale | undefined {
  return SUPPORTED_LOCALES.find((locale) => locale === tag);
}

export function resolveLocale(tag: string | null | undefined): AppLocale {
  if (tag === null || tag === undefined) return 'en';
  const normalized = asciiLower(tag.trim().replace(/_/g, '-'));
  return supported(normalized) ?? supported(normalized.split('-')[0] ?? '') ?? 'en';
}

function flatMessage(messages: unknown, path: string): string | null {
  if (typeof messages !== 'object' || messages === null) return null;
  const value: unknown = (messages as Record<string, unknown>)[path];
  return typeof value === 'string' ? value : null;
}

export function createAppI18n(locale: AppLocale): AppI18n {
  return createI18n({
    legacy: false,
    locale,
    fallbackLocale: 'en',
    messages: { en, tr },
    messageResolver: flatMessage,
    missingWarn: import.meta.env.DEV,
    fallbackWarn: import.meta.env.DEV,
  });
}
