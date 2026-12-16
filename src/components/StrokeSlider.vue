<script setup lang="ts">
import { STROKE_PT } from '../annotation';
import RangeSlider from './RangeSlider.vue';

withDefaults(defineProps<{ label: string; value: number; floatingSample?: boolean }>(), {
  floatingSample: false,
});

defineEmits<{ input: [pt: number]; change: [pt: number] }>();
</script>

<template>
  <RangeSlider
    class="stroke"
    :label="label"
    :min="STROKE_PT.min"
    :max="STROKE_PT.max"
    :value="value"
    suffix="pt"
    @input="$emit('input', $event)"
    @change="$emit('change', $event)"
  >
    <template #default="{ value: shown }">
      <span
        class="sample"
        :class="{ 'sample--floating': floatingSample }"
        data-test="stroke-sample"
        aria-hidden="true"
      >
        <span class="sample__line" :style="{ blockSize: `${shown}px` }" />
      </span>
    </template>
  </RangeSlider>
</template>

<style scoped>
.sample {
  display: grid;
  flex: none;
  align-items: center;
  inline-size: 64px;
  block-size: 64px;
}

.sample--floating {
  position: absolute;
  inset-block-start: 100%;
  box-sizing: content-box;
  margin-block-start: 8px;
  padding: 8px;
  border: 1px solid var(--border-panel);
  border-radius: var(--r-12);
  background: var(--surface-panel);
  box-shadow: var(--shadow-toolbar);
  pointer-events: none;
  visibility: hidden;
}

@media (max-width: 899px) {
  .sample--floating {
    inset-inline-end: 8px;
  }
}

.stroke:is(:active, :has(:focus-visible)) .sample--floating {
  visibility: visible;
}

.sample__line {
  background: var(--text-primary);
}
</style>
