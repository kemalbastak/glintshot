<script setup lang="ts">
import { computed, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import type { Box } from '../../../annotation';
import { pxStyle, sizeLabelValues } from '../../../annotation-ui/placement';
import { placeSizeLabel } from '../selection/placement';
import { useElementSize } from '../use-overlay';

const props = defineProps<{ selection: Box; scale: number; monitor: Box }>();

const LABEL_HEIGHT = 28;

const { t } = useI18n();
const root = useTemplateRef<HTMLElement>('root');
const size = useElementSize(root);
const values = computed(() => sizeLabelValues(props.selection));
const position = computed(() => {
  const { selection, scale, monitor } = props;
  const rect = {
    x: selection.x / scale,
    y: selection.y / scale,
    width: selection.width / scale,
    height: selection.height / scale,
  };
  const label = { width: size.value.width, height: LABEL_HEIGHT };
  return { ...pxStyle(placeSizeLabel(rect, label, monitor)), height: `${LABEL_HEIGHT}px` };
});
</script>

<template>
  <div ref="root" class="size-label" :style="position">{{ t('capture.sizeLabel', values) }}</div>
</template>

<style scoped>
.size-label {
  position: absolute;
  display: flex;
  align-items: center;
  padding-block: 5px;
  padding-inline: 10px;
  border-radius: var(--r-6);
  background: var(--surface-sunken);
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  line-height: 1;
  white-space: nowrap;
  pointer-events: none;
}
</style>
