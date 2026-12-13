<script setup lang="ts" generic="T extends string">
interface Option {
  value: T;
  label: string;
  disabled?: boolean;
}

defineProps<{ label: string; options: readonly Option[]; hintId?: string }>();

const value = defineModel<T>({ required: true });

function choose(option: Option): void {
  if (!option.disabled && option.value !== value.value) value.value = option.value;
}
</script>

<template>
  <div class="segmented" role="group" :aria-label="label">
    <button
      v-for="option in options"
      :key="option.value"
      type="button"
      tabindex="0"
      class="segmented__option"
      :aria-pressed="option.value === value"
      :aria-disabled="option.disabled || undefined"
      :aria-describedby="option.disabled ? hintId : undefined"
      @click="choose(option)"
    >
      {{ option.label }}
    </button>
  </div>
</template>

<style scoped>
.segmented {
  display: inline-flex;
  flex: 0 1 auto;
  flex-wrap: wrap;
  min-inline-size: 0;
  padding: 2px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-8);
  background: var(--surface-control);
}

.segmented__option {
  flex: 1 0 auto;
  min-inline-size: var(--hit-36);
  max-inline-size: 100%;
  min-block-size: var(--hit-36);
  padding-block: 0;
  padding-inline: 12px;
  border: 0;
  border-radius: var(--r-6);
  background: transparent;
  color: var(--text-secondary);
  font-size: 13px;
  cursor: pointer;
}

.segmented__option[aria-disabled='true'] {
  color: var(--text-muted);
  cursor: default;
}

.segmented__option[aria-pressed='true'] {
  background: var(--surface-segment-on);
  color: var(--text-primary);
  font-weight: 600;
}
</style>
