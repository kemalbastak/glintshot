<script setup lang="ts">
import { computed, onBeforeUnmount, shallowRef, watch } from 'vue';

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

const emit = defineEmits<{ input: [value: number]; change: [value: number] }>();

defineSlots<{ default?: (props: { value: number }) => unknown }>();

const draft = shallowRef(props.value);
let dragStart: number | null = null;

watch(
  () => props.value,
  (value) => {
    if (value === draft.value) return;
    draft.value = value;
    dragStart = null;
  },
);

const textOf = (value: number): string =>
  props.suffix ? `${value} ${props.suffix}` : String(value);

const widestText = computed(() => `${textOf(props.max).length}ch`);

const valueOf = (event: Event): number => (event.target as HTMLInputElement).valueAsNumber;

function move(event: Event): void {
  const value = valueOf(event);
  dragStart ??= draft.value;
  if (value === dragStart) dragStart = null;
  draft.value = value;
  emit('input', value);
}

function commit(event: Event): void {
  const value = valueOf(event);
  const before = dragStart ?? draft.value;
  dragStart = null;
  draft.value = value;
  if (value !== before) emit('change', value);
}

onBeforeUnmount(() => {
  if (dragStart !== null) emit('input', dragStart);
});
</script>

<template>
  <span class="range">
    <input
      type="range"
      tabindex="0"
      class="range__input"
      :aria-label="label"
      :aria-valuetext="suffix ? textOf(draft) : undefined"
      :min="min"
      :max="max"
      :step="step"
      :value="draft"
      :disabled="disabled"
      :aria-disabled="disabled || undefined"
      @input="move"
      @change="commit"
    />
    <slot :value="draft" />
    <output class="range__value" aria-hidden="true" :style="{ minInlineSize: widestText }">{{
      textOf(draft)
    }}</output>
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

.range__input:disabled ~ .range__value {
  color: var(--text-disabled);
}

.range__value {
  flex: none;
  color: var(--text-secondary);
  font-size: 13px;
  font-variant-numeric: tabular-nums;
  text-align: end;
  white-space: nowrap;
}
</style>
