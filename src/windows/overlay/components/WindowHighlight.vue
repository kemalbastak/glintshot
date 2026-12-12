<script setup lang="ts">
import type { Box } from '../../../annotation';
import { outlineStyle, scrimStyles } from './spotlight';

defineProps<{ rect: Box; monitor: Box }>();
</script>

<template>
  <div class="highlight" aria-hidden="true">
    <div
      v-for="(style, index) in scrimStyles(rect, monitor)"
      :key="index"
      class="scrim"
      :style="style"
    />
    <div class="outline" :style="outlineStyle(rect)" />
  </div>
</template>

<style scoped>
.highlight {
  position: absolute;
  inset: 0;
  overflow: hidden;
  pointer-events: none;
}

.scrim,
.outline {
  position: absolute;
}
</style>
