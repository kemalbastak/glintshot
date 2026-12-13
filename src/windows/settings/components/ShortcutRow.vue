<script setup lang="ts">
import { computed, nextTick, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import Icon from '../../../components/Icon.vue';
import IconButton from '../../../components/IconButton.vue';
import { acceleratorLabel, heldLabel } from '../../../i18n/shortcuts';
import { usePlatform } from '../../platform';
import type { RecorderState } from '../recorder';
import KeyCap, { type CapLook } from './KeyCap.vue';
import SettingsRow from './SettingsRow.vue';

const props = defineProps<{
  name: string;
  stored: string | null;
  state: RecorderState;
  note?: string;
  error?: string;
  compact?: boolean;
}>();

const emit = defineEmits<{ start: []; stop: []; cancel: []; useAnyway: [] }>();

const { t } = useI18n();
const platform = usePlatform();
const cap = useTemplateRef<InstanceType<typeof KeyCap>>('cap');

const accelerator = computed(() => {
  const { state, stored } = props;
  return state.kind === 'saving' || state.kind === 'pending-warning' ? state.accelerator : stored;
});

const text = computed(() => {
  const { state } = props;
  if (state.kind === 'recording') {
    return heldLabel(state.live, platform) || t('shortcuts.recording');
  }
  return accelerator.value === null
    ? t('shortcuts.assign')
    : acceleratorLabel(accelerator.value, platform);
});

const look = computed<CapLook>(() => {
  const { kind } = props.state;
  if (kind === 'recording') return 'recording';
  if (kind === 'pending-warning') return 'warning';
  return accelerator.value === null ? 'unassigned' : 'set';
});

const cancellable = computed(
  () => props.state.kind === 'recording' || props.state.kind === 'pending-warning',
);

function start(): void {
  cap.value?.focus();
  emit('start');
}

async function leave(how: 'cancel' | 'useAnyway'): Promise<void> {
  if (how === 'cancel') emit('cancel');
  else emit('useAnyway');
  await nextTick();
  cap.value?.focus();
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && props.state.kind === 'pending-warning') void leave('cancel');
}
</script>

<template>
  <SettingsRow :label="name" :help="note" :error="error" @keydown="onKeydown">
    <IconButton
      v-if="cancellable"
      icon="close"
      :label="t('shortcuts.cancelRecording')"
      @mousedown.prevent
      @click="leave('cancel')"
    />
    <KeyCap
      ref="cap"
      :label="t('shortcuts.change', { name })"
      :text="text"
      :look="look"
      :compact="compact"
      @click="start"
      @blur="emit('stop')"
    />
    <template v-if="state.kind === 'pending-warning'" #warning>
      <Icon name="warning" :size="14" />
      <span class="shortcut__warning">{{ t('shortcuts.warning.reserved') }}</span>
      <Button @click="leave('useAnyway')">{{ t('shortcuts.useAnyway') }}</Button>
    </template>
  </SettingsRow>
</template>

<style scoped>
.shortcut__warning {
  flex: 1 1 0;
  min-inline-size: 0;
  overflow-wrap: anywhere;
}
</style>
