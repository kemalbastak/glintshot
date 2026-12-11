<script setup lang="ts" generic="T extends string">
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
  <select v-model="value" class="select" :aria-label="label" :disabled="disabled">
    <option v-for="option in options" :key="option.value" :value="option.value">
      {{ option.label }}
    </option>
  </select>
</template>

<style scoped>
.select {
  min-block-size: 32px;
  padding-block: 0;
  padding-inline: 10px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-6);
  background: var(--surface-control);
  color: var(--text-primary);
  font-size: 13px;
  accent-color: var(--color-accent);
  cursor: pointer;
}

.select:disabled {
  color: var(--text-disabled);
  cursor: default;
}
</style>
