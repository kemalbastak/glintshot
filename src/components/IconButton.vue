<script setup lang="ts">
import Icon from './Icon.vue';
import type { IconName } from './icons';

withDefaults(
  defineProps<{
    label: string;
    icon: IconName;
    pressed?: boolean;
    disabled?: boolean;
    size?: 'md' | 'lg';
  }>(),
  { pressed: undefined, disabled: false, size: 'md' },
);

defineEmits<{ click: [event: MouseEvent] }>();
</script>

<template>
  <button
    type="button"
    tabindex="0"
    class="icon-button"
    :class="{ 'icon-button--lg': size === 'lg' }"
    :aria-label="label"
    :aria-pressed="pressed"
    :disabled="disabled"
    @click="$emit('click', $event)"
  >
    <Icon :name="icon" />
  </button>
</template>

<style scoped>
.icon-button {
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
  color: inherit;
  cursor: pointer;
}

.icon-button--lg {
  inline-size: var(--hit-40);
  block-size: var(--hit-40);
}

.icon-button:hover:enabled,
.icon-button[aria-pressed='true'] {
  background: var(--surface-selected);
}

.icon-button[aria-pressed='true'] {
  color: var(--color-accent);
}

.icon-button:disabled {
  color: var(--text-disabled);
  cursor: default;
}
</style>
