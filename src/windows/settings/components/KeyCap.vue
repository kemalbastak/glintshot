<script setup lang="ts">
import { useId, useTemplateRef } from 'vue';

export type CapLook = 'set' | 'unassigned' | 'recording' | 'warning';

defineProps<{ label: string; text: string; look: CapLook; compact?: boolean }>();

defineEmits<{ click: []; blur: [] }>();

const button = useTemplateRef<HTMLButtonElement>('button');
const textId = useId();

defineExpose({ focus: () => button.value?.focus() });
</script>

<template>
  <button
    ref="button"
    type="button"
    tabindex="0"
    class="cap"
    :class="[`cap--${look}`, { 'cap--compact': compact }]"
    :aria-label="label"
    :aria-describedby="textId"
    @click="$emit('click')"
    @blur="$emit('blur')"
  >
    <kbd :id="textId" class="cap__keys">{{ text }}</kbd>
  </button>
</template>

<style scoped>
.cap {
  display: inline-flex;
  flex: 0 1 auto;
  align-items: center;
  justify-content: flex-end;
  min-inline-size: 120px;
  min-block-size: var(--hit-36);
  padding-block: 0;
  padding-inline: 8px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-6);
  background: var(--surface-control);
  color: var(--text-primary);
  font-size: 13px;
  cursor: pointer;
}

.cap--compact {
  justify-content: center;
  min-inline-size: var(--hit-36);
}

.cap:hover {
  background: var(--surface-selected);
}

.cap__keys {
  font-family: var(--font-ui);
  letter-spacing: 0.08em;
  overflow-wrap: anywhere;
}

.cap--unassigned {
  border-color: var(--grip);
  border-style: dashed;
  background: transparent;
  color: var(--text-muted);
}

.cap--unassigned .cap__keys,
.cap--recording .cap__keys {
  letter-spacing: normal;
}

.cap--recording,
.cap--recording:hover {
  padding-inline: 7px;
  border: 2px solid var(--color-accent);
  background: var(--color-accent-tint);
  color: var(--color-accent);
  font-weight: 600;
}

.cap--warning,
.cap--warning:hover {
  border-color: var(--warning-text);
  background: transparent;
  color: var(--warning-text);
}
</style>
