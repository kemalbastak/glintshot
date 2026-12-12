<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import { STROKE_PX, type StrokeLevel } from '../annotation';

defineProps<{ stroke: StrokeLevel }>();

defineEmits<{ stroke: [stroke: StrokeLevel] }>();

const { t } = useI18n();
const levels = Object.keys(STROKE_PX) as StrokeLevel[];
</script>

<template>
  <div class="strokes" role="group" :aria-label="t('popover.stroke')">
    <button
      v-for="level in levels"
      :key="level"
      type="button"
      tabindex="0"
      class="stroke"
      :aria-label="t(`stroke.${level}`)"
      :aria-pressed="stroke === level"
      @click="$emit('stroke', level)"
    >
      <span class="stroke__bar" :style="{ height: `${STROKE_PX[level]}px` }" />
    </button>
  </div>
</template>

<style scoped>
.strokes {
  display: flex;
  flex: none;
  gap: var(--option-gap, 2px);
}

.stroke {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  inline-size: var(--hit-36);
  block-size: var(--hit-36);
  padding: 0;
  border: 0;
  border-radius: var(--r-8);
  background: transparent;
  cursor: pointer;
}

.stroke:hover,
.stroke[aria-pressed='true'] {
  background: var(--surface-selected);
}

.stroke__bar {
  inline-size: 20px;
  border-radius: var(--r-pill);
  background: var(--text-primary);
}
</style>
