import { createApp } from 'vue';
import '../../styles/base.css';
import { createAppI18n } from '../../i18n';
import { installLocaleSync } from '../../i18n/locale-sync';
import { finishCapture, invokeCommand } from '../../ipc/commands';
import { internalError, reportError, toGlintError, type GlintError } from '../../ipc/errors';
import OverlayApp from './OverlayApp.vue';
import { OverlaySession, connectOverlayEvents, type OverlayBridge } from './session';

const report = (error: GlintError): void => reportError('overlay', error);

const bridge: OverlayBridge = {
  async painted(captureId, monitorId) {
    await invokeCommand('overlay_painted', { captureId, monitorId });
  },
  async cancel(captureId) {
    await invokeCommand('overlay_cancel', { captureId });
  },
  finish: finishCapture,
  pickImage: () => invokeCommand('insert_image_pick', {}),
  async claim(captureId, monitorId) {
    await invokeCommand('overlay_claim_selection', { captureId, monitorId });
  },
  async rememberTool(toolState) {
    await invokeCommand('remember_tool_state', { toolState });
  },
  report,
};

function monitorIdOf(windowLabel: string): number {
  const id = /^overlay-(\d+)$/.exec(windowLabel)?.[1];
  if (id === undefined) throw internalError();
  return Number(id);
}

async function start(): Promise<void> {
  const { locale, windowLabel } = await invokeCommand('app_info', {});
  const i18n = createAppI18n(locale);
  document.documentElement.lang = locale;
  const session = new OverlaySession(document.createElement('div'), bridge, () =>
    i18n.global.t('tool.text'),
  );
  const fail = (error: unknown): void => void session.fail(error);
  window.addEventListener('error', (event) => fail(event.error));
  window.addEventListener('unhandledrejection', (event) => fail(event.reason));
  const app = createApp(OverlayApp, { session });
  app.config.errorHandler = fail;
  app.use(i18n).mount('#app');
  const monitorId = monitorIdOf(windowLabel);
  await Promise.all([installLocaleSync(i18n), connectOverlayEvents(session, monitorId)]);
  await invokeCommand('overlay_ready', { monitorId });
}

start().catch((error: unknown) => report(toGlintError(error)));
