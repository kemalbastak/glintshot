<script setup lang="ts">
import { computed, useTemplateRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import type { Box, Pt } from '../../../annotation';
import { pxStyle } from '../../../annotation-ui/placement';
import type { SelState } from '../../../annotation-ui/selection-machine';
import { placeLoupe } from '../selection/placement';
import type { OverlayCapture } from '../session';

defineOptions({ name: 'OverlayLoupe' });

const props = defineProps<{
  phase: SelState['phase'];
  point: Pt;
  scale: number;
  monitor: Box;
  source: OverlayCapture['source'];
}>();

const GRID_SIZE = 120;
const SAMPLE_SIZE = 15;
const LOUPE_SIZE = { width: GRID_SIZE, height: 142 };

const { t } = useI18n();
const grid = useTemplateRef<HTMLCanvasElement>('grid');
const visible = computed(() => props.phase === 'creating' || props.phase === 'resizing');
const position = computed(() => {
  const cursor = { x: props.point.x / props.scale, y: props.point.y / props.scale };
  return pxStyle(placeLoupe(cursor, LOUPE_SIZE, props.monitor), LOUPE_SIZE);
});

function magnify(): void {
  const canvas = grid.value;
  if (!canvas) return;
  const context = canvas.getContext('2d');
  if (!context) throw new Error('2d canvas context unavailable');
  const reach = (SAMPLE_SIZE - 1) / 2;
  context.imageSmoothingEnabled = false;
  context.clearRect(0, 0, GRID_SIZE, GRID_SIZE);
  context.drawImage(
    props.source,
    props.point.x - reach,
    props.point.y - reach,
    SAMPLE_SIZE,
    SAMPLE_SIZE,
    0,
    0,
    GRID_SIZE,
    GRID_SIZE,
  );
}

watch([grid, () => props.point, () => props.source], magnify, { flush: 'post' });
</script>

<template>
  <div v-if="visible" class="loupe" :style="position" aria-hidden="true">
    <div class="loupe__view">
      <canvas ref="grid" class="loupe__canvas" :width="GRID_SIZE" :height="GRID_SIZE" />
    </div>
    <div class="loupe__coords">{{ t('capture.loupeCoords', { x: point.x, y: point.y }) }}</div>
  </div>
</template>

<style scoped>
.loupe {
  position: absolute;
  overflow: hidden;
  border-radius: var(--r-8);
  outline: 1px solid var(--border-strong);
  background: var(--surface-sunken);
  pointer-events: none;
}

.loupe__view {
  position: relative;
  inline-size: 120px;
  block-size: 120px;
}

.loupe__canvas {
  display: block;
  inline-size: 120px;
  block-size: 120px;
  image-rendering: pixelated;
}

.loupe__view::before,
.loupe__view::after {
  content: '';
  position: absolute;
  inset: 0;
}

.loupe__view::before {
  background:
    repeating-linear-gradient(to right, transparent 0 7px, var(--border-strong) 7px 8px),
    repeating-linear-gradient(to bottom, transparent 0 7px, var(--border-strong) 7px 8px);
  opacity: 0.35;
}

.loupe__view::after {
  background:
    linear-gradient(var(--color-accent), var(--color-accent)) center / 1px 100% no-repeat,
    linear-gradient(var(--color-accent), var(--color-accent)) center / 100% 1px no-repeat;
}

.loupe__coords {
  block-size: 22px;
  color: var(--text-primary);
  font-family: var(--font-mono);
  font-size: 11px;
  line-height: 22px;
  text-align: center;
}
</style>
