<script setup lang="ts">
import { computed, onBeforeUpdate, onUpdated, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import Icon from '../../../components/Icon.vue';
import Toggle from '../../../components/Toggle.vue';
import type { MessageSchema } from '../../../i18n';
import type {
  SettingsJsonV1,
  UpdaterActivity,
  UpdaterProblem,
  UpdaterStateName,
  UpdaterView,
} from '../../../ipc/types';
import { useSettingsStore } from '../../../stores/settings';
import { useUpdaterStore } from '../../../stores/updater';
import { useShortcutText } from '../shortcut-text';
import SettingsRow from './SettingsRow.vue';

type MessageKey = keyof MessageSchema;
interface StateText {
  title: MessageKey;
  text?: (view: UpdaterView) => MessageKey;
}

const props = defineProps<{ switches: SettingsJsonV1['updates']; links: boolean }>();

defineEmits<{ openRelease: [] }>();

const PROBLEMS = {
  offline: 'updater.problem.offline',
  server: 'updater.problem.server',
  invalid: 'updater.problem.invalid',
  download: 'updater.problem.download',
  signature: 'updater.problem.signature',
} as const satisfies Record<UpdaterProblem, MessageKey>;

const ACTIVITIES = {
  checking: 'updater.activity.checking',
  downloading: 'updater.activity.downloading',
  installing: 'updater.activity.installing',
} as const satisfies Record<UpdaterActivity, MessageKey>;

const STATES: Record<UpdaterStateName, StateText> = {
  unconfigured: { title: 'updater.unconfigured.title' },
  idle: {
    title: 'updater.idle.title',
    text: ({ lastCheck }) => (lastCheck === null ? 'updater.neverChecked' : 'updater.lastCheck'),
  },
  checking: { title: 'updater.checking.title' },
  available: { title: 'updater.available.title' },
  downloading: { title: 'updater.downloading.title' },
  ready: {
    title: 'updater.ready.title',
    text: ({ installsOnQuit }) =>
      installsOnQuit ? 'updater.ready.onQuit' : 'updater.ready.onlyRestart',
  },
  'manual-only': {
    title: 'updater.manual-only.title',
    text: () => (props.links ? 'updater.manual-only.text' : 'updater.manual-only.noLink'),
  },
  'check-failed': { title: 'updater.check-failed.title' },
  'signature-invalid': { title: 'updater.signature-invalid.title' },
  'install-failed': {
    title: 'updater.install-failed.title',
    text: () => 'updater.install-failed.text',
  },
};

const WITHOUT_CHECK: ReadonlySet<UpdaterStateName> = new Set([
  'unconfigured',
  'checking',
  'downloading',
]);

const { t, locale } = useI18n();
const { commandErrorText } = useShortcutText();
const settings = useSettingsStore();
const updater = useUpdaterStore();

const view = computed(() => updater.view);
const isInstalling = computed(() => view.value?.activity === 'installing');
const isDownloading = computed(
  () => view.value?.state === 'downloading' || view.value?.activity === 'downloading',
);
const barStyle = computed(() => {
  const percent = view.value?.percent ?? null;
  return percent === null ? undefined : { inlineSize: `${percent}%` };
});
const mayCheck = computed(
  () => view.value && view.value.activity === null && !WITHOUT_CHECK.has(view.value.state),
);

const lines = computed(() => {
  const shown = view.value;
  if (!shown) return [];
  const { state, version, lastCheck, activity, problem } = shown;
  const time =
    lastCheck === null
      ? ''
      : new Intl.DateTimeFormat(locale.value, {
          dateStyle: 'medium',
          timeStyle: 'short',
        }).format(lastCheck);
  const { title, text } = STATES[state];
  const keys = [
    title,
    text?.(shown),
    activity && ACTIVITIES[activity],
    problem && PROBLEMS[problem],
  ];
  return keys.flatMap((key) => (key ? [t(key, { version: version ?? '', time })] : []));
});

const status = useTemplateRef<HTMLElement>('status');
const actions = useTemplateRef<HTMLElement>('actions');
let wasInActions = false;

const isInActions = (): boolean => actions.value?.contains(document.activeElement) ?? false;

onBeforeUpdate(() => {
  wasInActions = isInActions();
});
onUpdated(() => {
  if (wasInActions && !isInActions()) status.value?.focus();
});
</script>

<template>
  <div class="updates" data-test="updates">
    <div ref="status" class="updates__status" role="status" aria-live="polite" tabindex="-1">
      <p v-for="(line, index) in lines" :key="index" class="updates__line">
        <Icon
          v-if="index === 0 && view?.state === 'idle'"
          class="updates__check"
          name="check"
          :size="16"
        />
        {{ line }}
      </p>
    </div>

    <div v-if="isDownloading" class="updates__download">
      <div
        class="updates__progress"
        role="progressbar"
        :aria-label="t('updater.progress')"
        aria-valuemin="0"
        aria-valuemax="100"
        :aria-valuenow="view?.percent ?? undefined"
      >
        <div class="updates__bar" :style="barStyle"></div>
      </div>
      <span v-if="view && view.percent !== null" class="updates__percent">
        {{ t('updater.percent', { percent: view.percent }) }}
      </span>
    </div>

    <section v-if="view?.notes" class="updates__notes">
      <h3 class="updates__notes-title">{{ t('updater.notes') }}</h3>
      <p class="updates__notes-text">{{ view.notes }}</p>
    </section>

    <p v-if="updater.error" class="updates__error" role="alert">
      {{ commandErrorText(updater.error) }}
    </p>

    <div ref="actions" class="updates__actions">
      <Button v-if="!view && updater.error" @click="updater.load()">
        {{ t('common.retry') }}
      </Button>
      <Button
        v-if="view?.state === 'ready'"
        variant="primary"
        :disabled="isInstalling"
        @click="updater.install()"
      >
        {{ t('updater.restart') }}
      </Button>
      <Button v-if="view?.state === 'available'" variant="primary" @click="updater.download()">
        {{ t('updater.download') }}
      </Button>
      <Button
        v-if="view?.state === 'manual-only' && links"
        variant="primary"
        @click="$emit('openRelease')"
      >
        {{ t('updater.openRelease') }}
      </Button>
      <Button v-if="mayCheck" @click="updater.check()">{{ t('updater.check') }}</Button>
    </div>

    <div v-if="view && view.state !== 'unconfigured'">
      <SettingsRow>
        <Toggle
          class="updates__toggle"
          :label="t('updater.autoCheck')"
          :model-value="switches.autoCheck"
          @update:model-value="settings.apply({ op: 'setAutoCheck', value: $event })"
        />
      </SettingsRow>
      <SettingsRow>
        <Toggle
          class="updates__toggle"
          :label="t('updater.autoDownload')"
          :model-value="switches.autoDownload"
          @update:model-value="settings.apply({ op: 'setAutoDownload', value: $event })"
        />
      </SettingsRow>
    </div>
  </div>
</template>

<style scoped>
.updates {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.updates__status {
  display: flex;
  flex-direction: column;
  gap: 4px;
  border-radius: var(--r-4);
}

.updates__line,
.updates__error,
.updates__notes-text {
  margin: 0;
  overflow-wrap: anywhere;
}

.updates__line {
  color: var(--text-secondary);
  font-size: 13px;
}

.updates__line:first-child {
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--text-primary);
  font-size: 14px;
}

.updates__check {
  flex: none;
  color: var(--success);
}

.updates__download {
  display: flex;
  align-items: center;
  gap: 12px;
}

.updates__progress {
  flex: 1;
  block-size: 6px;
  overflow: hidden;
  border-radius: var(--r-pill);
  background: var(--surface-control);
}

.updates__progress:not([aria-valuenow]) .updates__bar {
  opacity: 0.5;
}

.updates__bar {
  block-size: 100%;
  background: var(--color-accent);
}

.updates__percent {
  color: var(--text-secondary);
  font-size: 13px;
  font-variant-numeric: tabular-nums;
}

.updates__notes-title {
  margin-block: 0 4px;
  margin-inline: 0;
  font-size: 13px;
  font-weight: 600;
}

.updates__notes-text {
  color: var(--text-secondary);
  font-size: 13px;
  white-space: pre-line;
}

.updates__error {
  color: var(--danger-text);
  font-size: 13px;
}

.updates__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
}

.updates__actions:empty {
  display: none;
}

.row .updates__toggle {
  flex: 1;
  flex-direction: row-reverse;
  justify-content: space-between;
  min-inline-size: 0;
  font-size: 14px;
}
</style>
