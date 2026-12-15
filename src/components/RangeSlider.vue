<script setup lang="ts">
import { computed, shallowRef, watch } from 'vue';

const props = withDefaults(
  defineProps<{
    label: string;
    value: number;
    min: number;
    max: number;
    step?: number;
    disabled?: boolean;
    suffix?: string;
  }>(),
  { step: 1, disabled: false, suffix: undefined },
);

const emit = defineEmits<{ change: [value: number] }>();

const draft = shallowRef(props.value);

watch(
  () => props.value,
  (value) => {
    draft.value = value;
  },
);

const withUnit = computed(() => (props.suffix ? `${draft.value} ${props.suffix}` : undefined));

const valueOf = (event: Event): number => (event.target as HTMLInputElement).valueAsNumber;

function commit(event: Event): void {
  draft.value = valueOf(event);
  if (draft.value !== props.value) emit('change', draft.value);
}
</script>

<template>
  <span class="range">
    <input
      type="range"
      tabindex="0"
      class="range__input"
      :aria-label="label"
      :aria-valuetext="withUnit"
      :min="min"
      :max="max"
      :step="step"
      :value="draft"
      :disabled="disabled"
      :aria-disabled="disabled || undefined"
      @input="draft = valueOf($event)"
      @change="commit"
    />
    <output class="range__value">{{ withUnit ?? draft }}</output>
  </span>
</template>

<style scoped>
.range {
  display: inline-flex;
  flex: 0 1 auto;
  align-items: center;
  gap: 12px;
  min-inline-size: 0;
}

.range__input {
  inline-size: 220px;
  min-inline-size: 0;
  block-size: var(--hit-36);
  margin: 0;
  accent-color: var(--color-accent);
  cursor: pointer;
}

.range__input:disabled {
  cursor: default;
}

.range__input:disabled + .range__value {
  color: var(--text-disabled);
}

.range__value {
  flex: none;
  min-inline-size: 2ch;
  color: var(--text-secondary);
  font-size: 13px;
  font-variant-numeric: tabular-nums;
  text-align: end;
  white-space: nowrap;
}
</style>
