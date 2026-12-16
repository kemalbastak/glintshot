<script setup lang="ts">
import { computed, useId } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import Select from '../../../components/Select.vue';
import Toggle from '../../../components/Toggle.vue';
import type { CommandErrorView, ErrorCode, SaveFormat, SettingsView } from '../../../ipc/types';
import { useSettingsStore } from '../../../stores/settings';
import { useShortcutText } from '../shortcut-text';
import { useReducedMotion } from '../use-reduced-motion';
import FilenamePatternField from './FilenamePatternField.vue';
import LanguageSelect from './LanguageSelect.vue';
import PermissionStatus from './PermissionStatus.vue';
import SettingsRow from './SettingsRow.vue';
import SettingsSection from './SettingsSection.vue';

const props = defineProps<{ view: SettingsView }>();

const INLINE_ERRORS: ReadonlySet<ErrorCode> = new Set(['autostart-failed', 'save-folder-invalid']);

const { t } = useI18n();
const { commandErrorText } = useShortcutText();
const store = useSettingsStore();
const isMotionReduced = useReducedMotion();
const shutterHelpId = useId();

const general = computed(() => props.view.settings.general);

const formats = computed(() => [
  { value: 'png' as const, label: t('format.png') },
  { value: 'jpg' as const, label: t('format.jpg') },
  { value: 'webp' as const, label: t('format.webp') },
]);

const message = (error: CommandErrorView | null | undefined): string | undefined =>
  error ? commandErrorText(error) : undefined;

const errorWith = (code: ErrorCode): CommandErrorView | null =>
  store.error?.code === code ? store.error : null;

const launchError = computed(() =>
  message(errorWith('autostart-failed') ?? props.view.launchError),
);
const folderError = computed(() => message(errorWith('save-folder-invalid')));
const otherError = computed(() =>
  store.error && !INLINE_ERRORS.has(store.error.code) ? message(store.error) : undefined,
);

let choosingFolder = false;

async function chooseFolder(): Promise<void> {
  if (choosingFolder) return;
  choosingFolder = true;
  await store.pickFolder();
  choosingFolder = false;
}
</script>

<template>
  <div id="general" class="general">
    <p v-if="otherError" class="general__error" role="alert">{{ otherError }}</p>

    <SettingsSection :title="t('settings.general.afterCapture')">
      <SettingsRow>
        <Toggle
          class="general__toggle"
          :label="t('settings.general.copyToClipboard')"
          :model-value="general.afterCapture.copyToClipboard"
          @update:model-value="store.apply({ op: 'setCopyToClipboard', value: $event })"
        />
      </SettingsRow>
      <SettingsRow>
        <Toggle
          class="general__toggle"
          :label="t('settings.general.showQuickCard')"
          :model-value="general.afterCapture.showQuickCard"
          @update:model-value="store.apply({ op: 'setShowQuickCard', value: $event })"
        />
      </SettingsRow>
      <SettingsRow
        :help="isMotionReduced ? t('settings.general.shutterReduced') : undefined"
        :help-id="shutterHelpId"
      >
        <Toggle
          class="general__toggle"
          :label="t('settings.general.shutterEffect')"
          :described-by="isMotionReduced ? shutterHelpId : undefined"
          :model-value="general.afterCapture.shutterEffect"
          @update:model-value="store.apply({ op: 'setShutterEffect', value: $event })"
        />
      </SettingsRow>
      <SettingsRow>
        <Toggle
          class="general__toggle"
          :label="t('settings.general.playSound')"
          :model-value="general.afterCapture.playSound"
          @update:model-value="store.apply({ op: 'setPlaySound', value: $event })"
        />
      </SettingsRow>
    </SettingsSection>

    <SettingsSection :title="t('settings.general.saving')">
      <SettingsRow :label="t('settings.general.location')" :error="folderError">
        <span class="general__folder">
          <span class="general__folder-full" data-test="folder-full">{{
            general.save.folder
          }}</span>
          <span
            class="general__folder-short"
            data-test="folder"
            aria-hidden="true"
            :title="general.save.folder"
          >
            <span class="general__folder-parent">{{ view.saveFolderParent }}</span>
            <span class="general__folder-name">{{ view.saveFolderName }}</span>
          </span>
        </span>
        <Button @click="chooseFolder">{{ t('common.change') }}</Button>
      </SettingsRow>
      <SettingsRow :label="t('settings.general.format')">
        <Select
          :label="t('settings.general.format')"
          :options="formats"
          :model-value="general.save.format"
          @update:model-value="store.apply({ op: 'setFormat', value: $event as SaveFormat })"
        />
      </SettingsRow>
      <FilenamePatternField
        :pattern="general.save.filenamePattern"
        :invalid="store.patternError"
        @change="store.apply({ op: 'setFilenamePattern', value: $event })"
      />
    </SettingsSection>

    <SettingsSection :title="t('settings.general.language')">
      <SettingsRow
        :label="t('settings.general.appLanguage')"
        :help="t('settings.general.languageHelp')"
      >
        <LanguageSelect :view="view" @change="store.apply({ op: 'setLanguage', value: $event })" />
      </SettingsRow>
    </SettingsSection>

    <SettingsSection :title="t('settings.general.system')">
      <SettingsRow :error="launchError">
        <Toggle
          class="general__toggle"
          :label="t('settings.general.launchAtLogin')"
          :model-value="general.launchAtLogin"
          @update:model-value="store.apply({ op: 'setLaunchAtLogin', value: $event })"
        />
      </SettingsRow>
      <SettingsRow :label="t('settings.general.screenRecording')">
        <PermissionStatus
          :permission="view.permission"
          @open-settings="store.openSystemSettings('open_screen_recording_settings')"
        />
      </SettingsRow>
    </SettingsSection>
  </div>
</template>

<style scoped>
.general {
  display: flex;
  flex-direction: column;
  gap: 24px;
}

.general__error {
  margin: 0;
  color: var(--danger-text);
  font-size: 13px;
}

.row .general__toggle {
  flex: 1;
  flex-direction: row-reverse;
  justify-content: space-between;
  min-inline-size: 0;
  font-size: 14px;
}

.general__folder {
  position: relative;
  min-inline-size: 0;
  max-inline-size: 50%;
  color: var(--text-secondary);
  font-size: 13px;
}

.general__folder-full {
  position: absolute;
  inset: 0;
  overflow: hidden;
  clip-path: inset(50%);
  overflow-wrap: anywhere;
}

.general__folder-short {
  display: flex;
}

.general__folder-parent,
.general__folder-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: pre;
}

.general__folder-name {
  flex-shrink: 0;
  max-inline-size: 100%;
}
</style>
