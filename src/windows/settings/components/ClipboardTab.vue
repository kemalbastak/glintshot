<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, shallowRef, useId, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import Icon from '../../../components/Icon.vue';
import ModalDialog from '../../../components/ModalDialog.vue';
import RangeSlider from '../../../components/RangeSlider.vue';
import Segmented from '../../../components/Segmented.vue';
import Select from '../../../components/Select.vue';
import Toggle from '../../../components/Toggle.vue';
import type { HistoryStateView, SettingsView } from '../../../ipc/types';
import { useSettingsStore } from '../../../stores/settings';
import { useShortcutText } from '../shortcut-text';
import { useClipboardHistory } from '../use-clipboard-history';
import ClearHistoryDialog from './ClearHistoryDialog.vue';
import ExcludedApps from './ExcludedApps.vue';
import SettingsRow from './SettingsRow.vue';
import SettingsSection from './SettingsSection.vue';

const props = defineProps<{ view: SettingsView }>();

const SIZE_STEP = 10;
const FOREVER = 'forever';
const OFFERED_DAYS: readonly number[] = [1, 7, 30, 90];
const CLEARED_MS = 4_000;

const { t } = useI18n();
const { commandErrorText } = useShortcutText();
const store = useSettingsStore();
const { history, ranges, error: historyError, clear } = useClipboardHistory();
const typesHelpId = useId();
const ocrHelpId = useId();
const footer = useTemplateRef<HTMLElement>('footer');

const clipboard = computed(() => props.view.settings.clipboard);

const positions = computed(() => [
  {
    value: 'bottom' as const,
    label: t('settings.clipboard.position.bottom'),
    icon: 'dockBottom' as const,
  },
  { value: 'top' as const, label: t('settings.clipboard.position.top'), icon: 'dockTop' as const },
  {
    value: 'left' as const,
    label: t('settings.clipboard.position.left'),
    icon: 'dockLeft' as const,
  },
  {
    value: 'right' as const,
    label: t('settings.clipboard.position.right'),
    icon: 'dockRight' as const,
  },
]);

const types = computed(() => [
  { kind: 'text' as const, label: t('settings.clipboard.type.text') },
  { kind: 'image' as const, label: t('settings.clipboard.type.image') },
  { kind: 'link' as const, label: t('settings.clipboard.type.link') },
  { kind: 'file' as const, label: t('settings.clipboard.type.file') },
  { kind: 'color' as const, label: t('settings.clipboard.type.color') },
]);
const savesNothing = computed(() => Object.values(clipboard.value.types).every((on) => !on));

const size = computed(() => {
  const { position, horizontalHeight, verticalWidth } = clipboard.value.shelf;
  const isVertical = position === 'left' || position === 'right';
  const op = isVertical ? ('setShelfWidth' as const) : ('setShelfHeight' as const);
  const stored = isVertical ? verticalWidth : horizontalHeight;
  const range = isVertical ? ranges.value?.vertical : ranges.value?.horizontal;
  if (!range) return { op, min: stored, max: stored, value: stored };
  const min = Math.floor(range.min);
  const max = Math.floor(range.max);
  return { op, min, max, value: Math.min(Math.max(stored, min), max) };
});

const retentions = computed(() => {
  const { retentionDays } = clipboard.value;
  const days = new Set([...OFFERED_DAYS, ...(retentionDays === null ? [] : [retentionDays])]);
  return [
    ...[...days]
      .sort((a, b) => a - b)
      .map((n) => ({ value: String(n), label: t('settings.clipboard.days', { n }) })),
    { value: FOREVER, label: t('settings.clipboard.forever') },
  ];
});
const shorterDays = shallowRef<number | null>(null);
const shownRetention = computed(() =>
  String(shorterDays.value ?? clipboard.value.retentionDays ?? FOREVER),
);

function chooseRetention(choice: string): void {
  const days = choice === FOREVER ? null : Number(choice);
  const stored = clipboard.value.retentionDays;
  if (days !== null && (stored === null || days < stored)) shorterDays.value = days;
  else void store.apply({ op: 'setRetentionDays', value: days });
}

function shortenRetention(value: number): void {
  shorterDays.value = null;
  void store.apply({ op: 'setRetentionDays', value });
}

const isClearOpen = shallowRef(false);
const clearing = shallowRef<HistoryStateView | null>(null);
const clearFailed = shallowRef(false);
const isCleared = shallowRef(false);
let clearedEnds: number | undefined;

const canClear = computed(
  () => history.value !== null && (history.value.total > 0 || history.value.oldCopy),
);

function askToClear(): void {
  clearFailed.value = false;
  isClearOpen.value = true;
}

async function clearHistory(keepPinned: boolean): Promise<void> {
  clearFailed.value = false;
  clearing.value = history.value;
  const error = await clear(keepPinned);
  clearing.value = null;
  clearFailed.value = error !== null;
  if (error) return;
  isClearOpen.value = false;
  isCleared.value = true;
  window.clearTimeout(clearedEnds);
  clearedEnds = window.setTimeout(() => (isCleared.value = false), CLEARED_MS);
  await nextTick();
  if (!canClear.value) footer.value?.focus();
}

onBeforeUnmount(() => window.clearTimeout(clearedEnds));
</script>

<template>
  <div class="clipboard">
    <p v-if="historyError" class="clipboard__error" role="alert">
      {{ commandErrorText(historyError) }}
    </p>

    <SettingsSection :title="t('settings.clipboard.appearance')">
      <SettingsRow :label="t('settings.clipboard.position')" wraps>
        <Segmented
          :label="t('settings.clipboard.position')"
          :options="positions"
          :model-value="clipboard.shelf.position"
          @update:model-value="store.apply({ op: 'setShelfPosition', value: $event })"
        />
      </SettingsRow>
      <SettingsRow
        :label="t('settings.clipboard.size')"
        :help="t('settings.clipboard.sizeHelp')"
        wraps
      >
        <RangeSlider
          :label="t('settings.clipboard.size')"
          :min="size.min"
          :max="size.max"
          :step="SIZE_STEP"
          :value="size.value"
          :disabled="!ranges"
          suffix="px"
          @change="store.apply({ op: size.op, value: $event })"
        />
      </SettingsRow>
    </SettingsSection>

    <SettingsSection :title="t('settings.clipboard.history')">
      <SettingsRow :help="clipboard.enabled ? undefined : t('settings.clipboard.saveOffHelp')">
        <Toggle
          class="clipboard__toggle"
          :label="t('settings.clipboard.save')"
          :model-value="clipboard.enabled"
          @update:model-value="store.apply({ op: 'setClipboardEnabled', value: $event })"
        />
        <template v-if="history?.readDenied" #warning>
          <Icon name="warning" :size="14" />
          <span class="clipboard__warning">{{ t('settings.clipboard.readDenied') }}</span>
          <Button @click="store.openSystemSettings('open_pasteboard_settings')">
            {{ t('settings.general.openSystemSettings') }}
          </Button>
        </template>
      </SettingsRow>
      <SettingsRow :label="t('settings.clipboard.keep')">
        <Select
          :label="t('settings.clipboard.keep')"
          :options="retentions"
          :model-value="shownRetention"
          @update:model-value="chooseRetention"
        />
      </SettingsRow>
      <SettingsRow
        :label="t('settings.clipboard.types')"
        :help="t('settings.clipboard.typesHelp')"
        :help-id="typesHelpId"
        wraps
      >
        <div
          class="clipboard__types"
          role="group"
          :aria-label="t('settings.clipboard.types')"
          :aria-describedby="typesHelpId"
        >
          <Toggle
            v-for="{ kind, label } in types"
            :key="kind"
            :label="label"
            :model-value="clipboard.types[kind]"
            @update:model-value="
              store.apply({ op: 'setClipboardType', value: { kind, on: $event } })
            "
          />
        </div>
        <template v-if="savesNothing" #warning>
          <Icon name="warning" :size="14" />
          <span class="clipboard__warning">{{ t('settings.clipboard.typesNone') }}</span>
        </template>
      </SettingsRow>
      <SettingsRow :help="t('settings.clipboard.ocrImagesHelp')" :help-id="ocrHelpId">
        <Toggle
          class="clipboard__toggle"
          :label="t('settings.clipboard.ocrImages')"
          :described-by="ocrHelpId"
          :model-value="clipboard.ocrImages"
          @update:model-value="store.apply({ op: 'setOcrImages', value: $event })"
        />
      </SettingsRow>
      <SettingsRow>
        <Toggle
          class="clipboard__toggle"
          :label="t('settings.clipboard.copySound')"
          :model-value="clipboard.copySound"
          @update:model-value="store.apply({ op: 'setCopySound', value: $event })"
        />
      </SettingsRow>
    </SettingsSection>

    <SettingsSection :title="t('settings.clipboard.privacy')">
      <SettingsRow>
        <Toggle
          class="clipboard__toggle"
          :label="t('settings.clipboard.mask')"
          :model-value="clipboard.maskSensitive"
          @update:model-value="store.apply({ op: 'setMaskSensitive', value: $event })"
        />
      </SettingsRow>
      <SettingsRow :help="t('settings.clipboard.skipManagersHelp')">
        <Toggle
          class="clipboard__toggle"
          :label="t('settings.clipboard.skipManagers')"
          :model-value="clipboard.skipPasswordManagers"
          @update:model-value="store.apply({ op: 'setSkipPasswordManagers', value: $event })"
        />
      </SettingsRow>
      <ExcludedApps :apps="clipboard.excludedApps" />
    </SettingsSection>

    <div ref="footer" class="clipboard__footer" tabindex="-1">
      <span class="clipboard__local">
        <Icon name="shield" :size="14" />
        {{ t('settings.clipboard.local') }}
      </span>
      <span class="clipboard__cleared" role="status">{{
        isCleared ? t('settings.clipboard.cleared') : ''
      }}</span>
      <Button variant="danger" :disabled="!canClear" @click="askToClear">
        {{ t('settings.clipboard.clear') }}
      </Button>
    </div>

    <ModalDialog
      v-if="shorterDays !== null"
      :title="t('settings.clipboard.shortenTitle')"
      :body="t('settings.clipboard.shortenBody', { n: shorterDays })"
      :confirm-label="t('settings.clipboard.shortenConfirm')"
      danger
      @confirm="shortenRetention(shorterDays)"
      @cancel="shorterDays = null"
    />
    <ClearHistoryDialog
      v-if="isClearOpen && history"
      :history="clearing ?? history"
      :busy="clearing !== null"
      :failed="clearFailed"
      @confirm="clearHistory"
      @cancel="isClearOpen = false"
    />
  </div>
</template>

<style scoped>
.clipboard {
  display: flex;
  flex-direction: column;
  gap: 24px;
}

.clipboard__error {
  margin: 0;
  color: var(--danger-text);
  font-size: 13px;
}

.row .clipboard__toggle {
  flex: 1;
  flex-direction: row-reverse;
  justify-content: space-between;
  min-inline-size: 0;
  font-size: 14px;
}

.clipboard__warning {
  flex: 1;
  min-inline-size: 0;
}

.clipboard__types {
  display: flex;
  flex-wrap: wrap;
  column-gap: 16px;
  min-inline-size: 0;
}

.clipboard__footer {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 12px;
}

.clipboard__local {
  display: inline-flex;
  flex: 1 1 auto;
  align-items: center;
  gap: 8px;
  color: var(--text-muted);
  font-size: 12px;
}

.clipboard__cleared {
  color: var(--text-secondary);
  font-size: 13px;
}
</style>
