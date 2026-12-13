<script setup lang="ts">
withDefaults(
  defineProps<{
    label?: string;
    help?: string;
    error?: string;
    helpId?: string;
    errorId?: string;
  }>(),
  { label: undefined, help: undefined, error: undefined, helpId: undefined, errorId: undefined },
);
</script>

<template>
  <div class="row" data-test="row">
    <div class="row__line">
      <span v-if="label" class="row__label">{{ label }}</span>
      <slot />
    </div>
    <div v-if="$slots.warning" class="row__warning" role="status"><slot name="warning" /></div>
    <p v-if="help" :id="helpId" class="row__help">{{ help }}</p>
    <p v-if="error" :id="errorId" class="row__error" role="alert">{{ error }}</p>
  </div>
</template>

<style scoped>
.row:not(:last-child) {
  border-block-end: 1px solid var(--border-subtle);
}

.row__line {
  display: flex;
  align-items: center;
  gap: 12px;
  min-block-size: var(--hit-44);
  padding-block: 4px;
  font-size: 14px;
}

.row__label {
  flex: 1 1 0;
  min-inline-size: 0;
  overflow-wrap: anywhere;
}

.row__help,
.row__error {
  margin: 0;
  padding-block-end: 10px;
  font-size: 12px;
}

.row__help {
  color: var(--text-muted);
}

.row__warning {
  display: flex;
  align-items: center;
  gap: 8px;
  padding-block-end: 10px;
  color: var(--warning-text);
  font-size: 12px;
}

.row__error {
  color: var(--danger-text);
}
</style>
