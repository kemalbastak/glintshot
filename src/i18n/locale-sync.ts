import { onEvent } from '../ipc/events';
import type { AppI18n } from './index';

export function installLocaleSync(i18n: AppI18n): Promise<() => void> {
  return onEvent('settings:changed', (view) => {
    i18n.global.locale.value = view.resolvedLocale;
    document.documentElement.lang = view.resolvedLocale;
  });
}
