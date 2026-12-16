<script setup lang="ts">
import { onMounted, useTemplateRef } from 'vue';
import PlacedPopover from './PlacedPopover.vue';

defineProps<{ anchor: Element | null; over?: boolean; label: string }>();

const emit = defineEmits<{ dismiss: []; lost: [] }>();

const menu = useTemplateRef<HTMLElement>('menu');

const items = (): HTMLElement[] => [
  ...(menu.value?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? []),
];

function keyDown(event: KeyboardEvent): void {
  event.stopPropagation();
  if (event.key === 'Enter' || event.key === ' ') return;
  event.preventDefault();
  if (event.key === 'Escape' || event.key === 'Tab') {
    emit('dismiss');
    return;
  }
  const all = items();
  const at = all.findIndex((item) => item === document.activeElement);
  const target = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: -1 }[event.key];
  if (target !== undefined) all.at(target % all.length)?.focus();
}

onMounted(() => {
  const all = items();
  (all.find((item) => item.getAttribute('aria-checked') === 'true') ?? all[0])?.focus();
});
</script>

<template>
  <PlacedPopover :anchor="anchor" :over="over" @dismiss="$emit('dismiss')" @lost="$emit('lost')">
    <div ref="menu" class="menu" role="menu" :aria-label="label" @keydown="keyDown">
      <slot />
    </div>
  </PlacedPopover>
</template>

<style scoped>
.menu :slotted(button) {
  display: flex;
  align-items: center;
  gap: 8px;
  inline-size: 100%;
  min-block-size: var(--hit-36);
  padding-block: 0;
  padding-inline: 10px;
  border: 0;
  border-radius: var(--r-6);
  background: transparent;
  font-size: 13px;
  text-align: start;
  cursor: pointer;
}

.menu :slotted(button:hover) {
  background: var(--surface-selected);
}

.menu :slotted(button:focus-visible) {
  outline-offset: -2px;
}
</style>
