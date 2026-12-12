<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import { sizeLabelValues } from '../../../annotation-ui/placement';
import Button from '../../../components/Button.vue';
import type { ShownCrop } from '../session';

defineProps<{ crop: ShownCrop }>();

defineEmits<{ apply: []; cancel: [] }>();

const { t } = useI18n();
</script>

<template>
  <div class="crop-bar" role="group" :aria-label="t('tool.crop')">
    <span class="size">{{ t('capture.sizeLabel', sizeLabelValues(crop.box)) }}</span>
    <span class="problem" role="status">{{ crop.tooSmall ? t('crop.tooSmall') : '' }}</span>
    <Button @click="$emit('cancel')">{{ t('action.cancel') }}</Button>
    <Button :disabled="crop.tooSmall" @click="$emit('apply')">{{ t('action.apply') }}</Button>
  </div>
</template>

<style scoped>
.crop-bar {
  position: absolute;
  inset-block-end: 16px;
  inset-inline: 16px;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  inline-size: fit-content;
  max-inline-size: calc(100% - 32px);
  margin-inline: auto;
  padding-block: 6px;
  padding-inline: 12px 6px;
  border: 1px solid var(--border-panel);
  border-radius: var(--r-12);
  background: var(--surface-panel);
  box-shadow: var(--shadow-toolbar);
  color: var(--text-primary);
}

.size {
  font-size: 13px;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.problem {
  color: var(--warning-text);
  font-size: 13px;
}

.problem:empty {
  display: none;
}
</style>
