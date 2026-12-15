<script setup lang="ts">
import { computed } from 'vue';
import type { Box, Pt } from '../../../annotation';
import { pxStyle } from '../../../annotation-ui/placement';

defineOptions({ name: 'OverlayCrosshair' });

const props = defineProps<{ at: Pt; monitor: Box }>();

const LINE = 1;

const lines = computed(() => {
  const { at, monitor } = props;
  const x = Math.min(at.x, monitor.x + monitor.width - LINE);
  const y = Math.min(at.y, monitor.y + monitor.height - LINE);
  return [
    pxStyle({ x, y: monitor.y }, { width: LINE, height: monitor.height }),
    pxStyle({ x: monitor.x, y }, { width: monitor.width, height: LINE }),
  ];
});
</script>

<template>
  <div class="crosshair" aria-hidden="true">
    <div v-for="(style, index) in lines" :key="index" class="crosshair__line" :style="style" />
  </div>
</template>

<style scoped>
.crosshair {
  position: absolute;
  inset: 0;
  overflow: hidden;
  pointer-events: none;
}

.crosshair__line {
  position: absolute;
  outline: 1px solid var(--surface-sunken);
  background: var(--handle-fill);
}
</style>
