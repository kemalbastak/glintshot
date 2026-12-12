<script setup lang="ts">
import { computed, type CSSProperties } from 'vue';
import type { Box } from '../../../annotation';
import { pxStyle } from '../../../annotation-ui/placement';
import { HANDLES, handlePoint } from '../../../annotation-ui/selection-machine';
import { ACCENT, LINE_WIDTH, outlineStyle, scrimStyles } from './spotlight';

const props = defineProps<{ rect: Box | null; monitor: Box }>();

const HANDLE_SIZE = 10;

const handles = computed(() => {
  const { rect } = props;
  if (!rect) return [];
  return HANDLES.map((handle) => {
    const centre = handlePoint(rect, handle);
    const corner = { x: centre.x - HANDLE_SIZE / 2, y: centre.y - HANDLE_SIZE / 2 };
    const style: CSSProperties = {
      ...pxStyle(corner, { width: HANDLE_SIZE, height: HANDLE_SIZE }),
      background: 'var(--handle-fill)',
      borderWidth: LINE_WIDTH,
      borderStyle: 'solid',
      borderColor: ACCENT,
      borderRadius: 'var(--r-2)',
    };
    return { handle, style };
  });
});
</script>

<template>
  <div class="chrome" aria-hidden="true">
    <div
      v-for="(style, index) in scrimStyles(rect, monitor)"
      :key="index"
      class="scrim"
      :style="style"
    />
    <div v-if="rect" class="outline" :style="outlineStyle(rect)" />
    <div v-for="{ handle, style } in handles" :key="handle" class="handle" :style="style" />
  </div>
</template>

<style scoped>
.chrome {
  position: absolute;
  inset: 0;
  overflow: hidden;
  pointer-events: none;
}

.scrim,
.outline,
.handle {
  position: absolute;
}
</style>
