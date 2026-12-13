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

const USER_OUTCOMES: ReadonlySet<ErrorCode> = new Set([
  'dialog-cancelled',
  'settings-invalid',
  'shortcut-needs-modifier',
  'shortcut-duplicate',
  'shortcut-reserved',
  'shortcut-in-use',
  'tool-key-invalid',
  'tool-key-duplicate',
]);
const EXPLAINED_IN_PLACE: ReadonlySet<SettingsPatchView['op']> = new Set([
  'setShortcut',
  'setToolKey',
]);

function failure(e: unknown): CommandErrorView {
  const error = toGlintError(e);
  if (!USER_OUTCOMES.has(error.code)) reportError('settings', error);
  return { code: error.code, messageKey: error.messageKey, params: { ...error.params } };
}

function patchedSettings(settings: SettingsJsonV1, patch: SettingsPatchView): SettingsJsonV1 {
  const { general, editor, updates } = settings;
  const { afterCapture, save } = general;
  const withGeneral = (change: Partial<SettingsJsonV1['general']>): SettingsJsonV1 => ({
    ...settings,
    general: { ...general, ...change },
  });
  const withEditor = (change: Partial<SettingsJsonV1['editor']>): SettingsJsonV1 => ({
    ...settings,
    editor: { ...editor, ...change },
  });
  switch (patch.op) {
    case 'setCopyToClipboard':
      return withGeneral({ afterCapture: { ...afterCapture, copyToClipboard: patch.value } });
    case 'setShowQuickCard':
      return withGeneral({ afterCapture: { ...afterCapture, showQuickCard: patch.value } });
    case 'setPlaySound':
      return withGeneral({ afterCapture: { ...afterCapture, playSound: patch.value } });
    case 'setFormat':
      return withGeneral({ save: { ...save, format: patch.value } });
    case 'setLanguage':
      return withGeneral({ language: patch.value });
    case 'setLaunchAtLogin':
      return withGeneral({ launchAtLogin: patch.value });
    case 'setDefaultColor':
      return withEditor({ defaultColor: patch.value });
    case 'setStrokeWidth':
      return withEditor({ strokeWidth: patch.value });
    case 'setFontSize':
      return withEditor({ fontSizePt: patch.value });
    case 'setArrowStyle':
      return withEditor({ arrowStyle: patch.value });
    case 'setMosaicMode':
      return withEditor({ mosaic: { ...editor.mosaic, mode: patch.value } });
    case 'setMosaicIntensity':
      return withEditor({ mosaic: { ...editor.mosaic, intensity: patch.value } });
    case 'setRememberLastTool':
      return withEditor({ rememberLastTool: patch.value });
    case 'setCloseAfterSave':
      return withEditor({ closeAfterSave: patch.value });
    case 'setSaveRetina2x':
      return withEditor({ saveRetina2x: patch.value });
    case 'setAutoCheck':
      return { ...settings, updates: { ...updates, autoCheck: patch.value } };
    case 'setAutoDownload':
      return { ...settings, updates: { ...updates, autoDownload: patch.value } };
    case 'setFilenamePattern':
    case 'setShortcut':
    case 'setToolKey':
    case 'resetShortcuts':
    case 'restoreShortcuts':
      return { ...settings };
  }
}

export const useSettingsStore = defineStore('settings', () => {
  const view = shallowRef<SettingsView | null>(null);
  const error = shallowRef<CommandErrorView | null>(null);
  const patternError = ref(false);
  let lastApply: Promise<CommandErrorView | null> = Promise.resolve(null);

  async function load(): Promise<void> {
    try {
      view.value = await invokeCommand('settings_get', {});
      error.value = null;
    } catch (e) {
      error.value = failure(e);
    }
  }

  async function persist(patch: SettingsPatchView): Promise<CommandErrorView | null> {
    const previous = view.value;
    if (!previous) return null;
    const optimistic = { ...previous, settings: patchedSettings(previous.settings, patch) };
    view.value = optimistic;
    try {
      view.value = await invokeCommand('settings_update', { patch });
      error.value = null;
      if (patch.op === 'setFilenamePattern') patternError.value = false;
      return null;
    } catch (e) {
      if (view.value?.settings === optimistic.settings) {
        view.value = { ...view.value, settings: previous.settings };
      }
      const cause = failure(e);
      if (cause.code === 'settings-invalid' && patch.op === 'setFilenamePattern') {
        patternError.value = true;
      } else if (!EXPLAINED_IN_PLACE.has(patch.op)) {
        error.value = cause;
      }
      return cause;
    }
  }

  function apply(patch: SettingsPatchView): Promise<CommandErrorView | null> {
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
