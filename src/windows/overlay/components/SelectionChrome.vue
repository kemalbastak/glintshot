<script setup lang="ts">
import { computed, type CSSProperties } from 'vue';
import type { Box } from '../../../annotation';
import { HANDLES, handlePoint } from '../selection/selection-machine';
import { pxStyle } from '../use-overlay';

const props = defineProps<{ rect: Box | null; monitor: Box }>();

const HANDLE_SIZE = 10;
const LINE_WIDTH = '1.5px';
const ACCENT = 'var(--color-accent)';

const scrims = computed<Box[]>(() => {
  const { rect, monitor } = props;
  if (!rect) return [monitor];
  const right = rect.x + rect.width;
  const bottom = rect.y + rect.height;
  const monitorRight = monitor.x + monitor.width;
  const monitorBottom = monitor.y + monitor.height;
  return [
    { x: monitor.x, y: monitor.y, width: monitor.width, height: rect.y - monitor.y },
    { x: monitor.x, y: rect.y, width: rect.x - monitor.x, height: rect.height },
    { x: right, y: rect.y, width: monitorRight - right, height: rect.height },
    { x: monitor.x, y: bottom, width: monitor.width, height: monitorBottom - bottom },
  ];
});

const scrimStyle = (box: Box): CSSProperties => ({
  ...pxStyle(box, box),
  background: 'var(--scrim)',
});

const outlineStyle = (rect: Box): CSSProperties => ({
  ...pxStyle(rect, rect),
  outlineWidth: LINE_WIDTH,
  outlineStyle: 'solid',
  outlineColor: ACCENT,
});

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
    <div v-for="(box, index) in scrims" :key="index" class="scrim" :style="scrimStyle(box)" />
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
