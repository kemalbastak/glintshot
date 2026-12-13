import { createApp, type Component, type Plugin } from 'vue';
import { createAppI18n } from '../i18n';
import { installLocaleSync } from '../i18n/locale-sync';
import { invokeCommand } from '../ipc/commands';
import { reportError, toGlintError } from '../ipc/errors';
import type { FrontendContext } from '../ipc/types';
import { providePlatform } from './platform';

async function mountWindow(
  root: Component,
  plugins: readonly Plugin[],
  report: (error: unknown) => void,
): Promise<void> {
  const { locale, platform } = await invokeCommand('app_info', {});
  const i18n = createAppI18n(locale);
  document.documentElement.lang = locale;
  const app = createApp(root);
  app.config.errorHandler = report;
  for (const plugin of plugins) app.use(plugin);
  app.use(providePlatform(platform)).use(i18n).mount('#app');
  await installLocaleSync(i18n);
}

export function startWindow(
  where: FrontendContext,
  root: Component,
  plugins: readonly Plugin[] = [],
): void {
  const report = (error: unknown): void => reportError(where, toGlintError(error));
  window.addEventListener('error', (event) => report(event.error));
  window.addEventListener('unhandledrejection', (event) => report(event.reason));
  mountWindow(root, plugins, report).catch(report);
}
