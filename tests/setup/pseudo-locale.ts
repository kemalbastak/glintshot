import { createAppI18n, type AppI18n, type MessageSchema } from '../../src/i18n';
import en from '../../src/locales/en.json';

function pseudo(message: string): string {
  return message.replace(/\{'[^']*'\}|\{[^}]*\}|[^\s{}|@]+/g, (part) =>
    part.startsWith('{') ? part : part + 'é'.repeat(Math.ceil(part.length * 0.4)),
  );
}

export function pseudoI18n(): AppI18n {
  const i18n = createAppI18n('en');
  const longer = Object.fromEntries(
    Object.entries(en).map(([key, message]) => [key, pseudo(message)]),
  ) as MessageSchema;
  i18n.global.setLocaleMessage('en', longer);
  return i18n;
}
