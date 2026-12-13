<script setup lang="ts">
import { computed, useTemplateRef } from 'vue';
import { placeToolbar, pxStyle } from '../../../annotation-ui/placement';
import type { Box } from '../../../annotation';
import { useElementSize } from '../use-overlay';

const props = defineProps<{ selection: Box; monitor: Box }>();

const root = useTemplateRef<HTMLElement>('root');
const size = useElementSize(root);
const position = computed(() => pxStyle(placeToolbar(props.selection, size.value, props.monitor)));
</script>

<template>
  <div ref="root" class="panel-bar" :style="position">
    <slot />
  </div>
</template>

<style scoped>
.panel-bar {
  position: absolute;
  display: flex;
  align-items: center;
  gap: 2px;
  inline-size: max-content;
  padding-block: 6px;
  padding-inline: 8px;
  border: 1px solid var(--border-panel);
  border-radius: var(--r-12);
  background: var(--surface-panel);
  box-shadow: var(--shadow-toolbar);
  color: var(--text-primary);
}
</style>
