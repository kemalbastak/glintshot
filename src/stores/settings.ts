import { defineStore } from 'pinia';
import { ref, shallowRef } from 'vue';
import { invokeCommand } from '../ipc/commands';
import { reportError, toGlintError } from '../ipc/errors';
import type {
  CommandErrorView,
  ErrorCode,
  SettingsJsonV1,
  SettingsPatchView,
  SettingsView,
} from '../ipc/types';

type General = SettingsJsonV1['general'];

const USER_OUTCOMES: ReadonlySet<ErrorCode> = new Set(['dialog-cancelled', 'settings-invalid']);

function failure(e: unknown): CommandErrorView {
  const error = toGlintError(e);
  if (!USER_OUTCOMES.has(error.code)) reportError('settings', error);
  return { code: error.code, messageKey: error.messageKey, params: { ...error.params } };
}

function patchedGeneral(general: General, patch: SettingsPatchView): General {
  const { afterCapture, save } = general;
  switch (patch.op) {
    case 'setCopyToClipboard':
      return { ...general, afterCapture: { ...afterCapture, copyToClipboard: patch.value } };
    case 'setShowQuickCard':
      return { ...general, afterCapture: { ...afterCapture, showQuickCard: patch.value } };
    case 'setPlaySound':
      return { ...general, afterCapture: { ...afterCapture, playSound: patch.value } };
    case 'setFormat':
      return { ...general, save: { ...save, format: patch.value } };
    case 'setLanguage':
      return { ...general, language: patch.value };
    case 'setLaunchAtLogin':
      return { ...general, launchAtLogin: patch.value };
    case 'setFilenamePattern':
      return general;
  }
}

function patched(view: SettingsView, patch: SettingsPatchView): SettingsView {
  const { settings } = view;
  return {
    ...view,
    settings: { ...settings, general: patchedGeneral(settings.general, patch) },
  };
}

export const useSettingsStore = defineStore('settings', () => {
  const view = shallowRef<SettingsView | null>(null);
  const error = shallowRef<CommandErrorView | null>(null);
  const patternError = ref(false);
  let lastApply: Promise<void> = Promise.resolve();

  async function load(): Promise<void> {
    try {
      view.value = await invokeCommand('settings_get', {});
      error.value = null;
    } catch (e) {
      error.value = failure(e);
    }
  }

  async function persist(patch: SettingsPatchView): Promise<void> {
    const previous = view.value;
    if (!previous) return;
    const optimistic = patched(previous, patch);
    view.value = optimistic;
    try {
      view.value = await invokeCommand('settings_update', { patch });
      error.value = null;
      if (patch.op === 'setFilenamePattern') patternError.value = false;
    } catch (e) {
      if (view.value?.settings === optimistic.settings) {
        view.value = { ...view.value, settings: previous.settings };
      }
      const cause = failure(e);
      if (cause.code === 'settings-invalid' && patch.op === 'setFilenamePattern') {
        patternError.value = true;
      } else {
        error.value = cause;
      }
    }
  }

  function apply(patch: SettingsPatchView): Promise<void> {
    lastApply = lastApply.then(() => persist(patch));
    return lastApply;
  }

  async function pickFolder(): Promise<void> {
    try {
      view.value = await invokeCommand('pick_save_folder', {});
      error.value = null;
    } catch (e) {
      const cause = failure(e);
      if (cause.code !== 'dialog-cancelled') error.value = cause;
    }
  }

  async function refreshPermission(): Promise<void> {
    try {
      const permission = await invokeCommand('permission_status', {});
      if (view.value) view.value = { ...view.value, permission };
    } catch (e) {
      error.value = failure(e);
    }
  }

  async function openSystemSettings(): Promise<void> {
    try {
      await invokeCommand('open_screen_recording_settings', {});
      error.value = null;
    } catch (e) {
      error.value = failure(e);
    }
  }

  return {
    view,
    error,
    patternError,
    load,
    apply,
    pickFolder,
    refreshPermission,
    openSystemSettings,
  };
});
