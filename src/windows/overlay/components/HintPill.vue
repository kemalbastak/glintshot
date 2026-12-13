<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { COPY_LETTER, UNDO_LETTER } from '../../../annotation-ui/keys';
import type { CaptureIntent, OverlayMode, Platform } from '../../../ipc/types';
import type { OverlayPhase } from '../use-overlay';

const props = defineProps<{
  phase: OverlayPhase;
  platform: Platform;
  mode: OverlayMode;
  intent: CaptureIntent;
}>();

const { t } = useI18n();

const combo = computed(() =>
  props.platform === 'macos'
    ? (letter: string) => `${t('key.mod.macos')}${letter}`
    : (letter: string) => `${t('key.mod.windows')}+${letter}`,
);

const segments = computed(() => {
  const cancel = { id: 'cancel', key: t('key.esc'), text: t('hint.cancel') };
  if (props.phase === 'selecting' && props.mode === 'window') {
    return [
      { id: 'window', key: t('key.click'), text: t('hint.selectWindow') },
      { id: 'mode', key: t('key.space'), text: t('hint.areaMode') },
      { id: 'leave', key: t('key.esc'), text: t('hint.areaMode') },
    ];
  }
  if (props.phase === 'selecting') {
    return [
      { id: 'select', key: t('key.drag'), text: t('hint.selectArea') },
      { id: 'mode', key: t('key.space'), text: t('hint.windowMode') },
      { id: 'ratio', key: t('key.shift'), text: t('hint.keepRatio') },
      cancel,
    ];
  }
  if (props.intent === 'text') {
    return [{ id: 'copyText', key: t('key.enter'), text: t('hint.copyText') }, cancel];
  }
  return [
    { id: 'done', key: t('key.enter'), text: t('hint.done') },
    { id: 'undo', key: combo.value(UNDO_LETTER), text: t('hint.undo') },
    { id: 'copy', key: combo.value(COPY_LETTER), text: t('hint.copyClose') },
    cancel,
  ];
});
</script>

<template>
  <div class="hint">
    <div v-for="segment in segments" :key="segment.id" class="hint__segment" data-segment>
      <b class="hint__key">{{ segment.key }}</b>
      <span>{{ segment.text }}</span>
    </div>
  </div>
</template>

<style scoped>
.hint {
  position: absolute;
  inset-block-end: 28px;
  inset-inline-start: 50%;
  display: flex;
  align-items: center;
  padding-block: 10px;
  padding-inline: 20px;
  border: 1px solid var(--border-panel);
  border-radius: var(--r-pill);
  background: var(--surface-panel);
  color: var(--text-secondary-alt);
  font-size: 13px;
  white-space: nowrap;
  pointer-events: none;
  transform: translateX(-50%);
}

.hint__segment {
  display: flex;
  align-items: center;
  gap: 5px;
}

.hint__segment + .hint__segment::before {
  content: '';
  inline-size: 1px;
  block-size: 14px;
  margin-inline: 12px 7px;
  background: var(--border-strong);
}

.hint__key {
  color: var(--text-primary);
  font-weight: 700;
}
</style>
