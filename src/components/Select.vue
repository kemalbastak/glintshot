<script setup lang="ts" generic="T extends string">
import Icon from './Icon.vue';

withDefaults(
  defineProps<{
    label: string;
    options: ReadonlyArray<{ value: T; label: string }>;
    disabled?: boolean;
  }>(),
  { disabled: false },
);

const value = defineModel<T>({ required: true });
</script>

<template>
  <span class="select">
    <select v-model="value" class="select__control" :aria-label="label" :disabled="disabled">
      <option v-for="option in options" :key="option.value" :value="option.value">
        {{ option.label }}
      </option>
    </select>
    <Icon class="select__chevron" name="chevronDown" :size="14" />
  </span>
</template>

<style scoped>
.select {
  position: relative;
  display: inline-flex;
  min-inline-size: 0;
}

.select__control {
  min-inline-size: 0;
  min-block-size: var(--hit-36);
  padding-block: 0;
  padding-inline: 10px 30px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-6);
  background: var(--surface-control);
  color: var(--text-primary);
  font-size: 13px;
  appearance: none;
  text-overflow: ellipsis;
  cursor: pointer;
}

.select__control:disabled {
  color: var(--text-disabled);
  cursor: default;
}

.select__chevron {
  position: absolute;
  inset-block-start: calc(50% - 7px);
  inset-inline-end: 10px;
  color: var(--text-muted);
  pointer-events: none;
}
</style>
