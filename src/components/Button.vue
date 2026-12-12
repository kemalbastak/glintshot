<script setup lang="ts">
withDefaults(
  defineProps<{
    variant?: 'primary' | 'secondary' | 'danger';
    size?: 'md' | 'lg';
    disabled?: boolean;
  }>(),
  { variant: 'secondary', size: 'md', disabled: false },
);

defineEmits<{ click: [event: MouseEvent] }>();
</script>

<template>
  <button
    type="button"
    tabindex="0"
    class="btn"
    :class="[`btn--${variant}`, `btn--${size}`]"
    :disabled="disabled"
    @click="$emit('click', $event)"
  >
    <slot />
  </button>
</template>

<style scoped>
.btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding-block: 0;
  padding-inline: 12px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-8);
  font-size: 13px;
  white-space: nowrap;
  cursor: pointer;
}

.btn--md {
  min-block-size: var(--hit-36);
}

.btn--lg {
  min-block-size: var(--hit-44);
}

.btn--primary {
  border-color: transparent;
  background: var(--color-accent);
  color: var(--color-on-accent);
  font-weight: 600;
}

.btn--primary:hover:enabled {
  background: var(--color-accent-hover);
}

.btn--secondary {
  background: var(--surface-control);
  color: var(--text-primary);
}

.btn--secondary:hover:enabled {
  background: var(--surface-selected);
}

.btn--danger {
  border-color: var(--danger-border);
  background: transparent;
  color: var(--danger-text);
}

.btn:disabled {
  border-color: var(--border-subtle);
  background: var(--surface-control);
  color: var(--text-disabled);
  cursor: default;
}
</style>
