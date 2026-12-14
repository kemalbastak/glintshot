<script setup lang="ts">
import { nextTick, onBeforeUnmount, shallowRef, useTemplateRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Icon from '../../../components/Icon.vue';
import type { IconName } from '../../../components/icons';
import type { ShelfPosition } from '../../../ipc/types';

const props = defineProps<{ position: ShelfPosition; moving: boolean }>();

const emit = defineEmits<{ change: [position: ShelfPosition]; leave: [] }>();

const docks: ReadonlyArray<{ position: ShelfPosition; icon: IconName; labelKey: string }> = [
  { position: 'bottom', icon: 'dockBottom', labelKey: 'settings.clipboard.position.bottom' },
  { position: 'top', icon: 'dockTop', labelKey: 'settings.clipboard.position.top' },
  { position: 'left', icon: 'dockLeft', labelKey: 'settings.clipboard.position.left' },
  { position: 'right', icon: 'dockRight', labelKey: 'settings.clipboard.position.right' },
];
const icons = Object.fromEntries(docks.map(({ position, icon }) => [position, icon])) as Record<
  ShelfPosition,
  IconName
>;

const { t } = useI18n();
const root = useTemplateRef<HTMLElement>('root');
const button = useTemplateRef<HTMLButtonElement>('button');
const items = useTemplateRef<HTMLButtonElement[]>('items');
const isOpen = shallowRef(false);

const itemAt = (index: number): HTMLButtonElement | undefined => items.value?.at(index);

async function toggle(): Promise<void> {
  if (props.moving) return;
  isOpen.value = !isOpen.value;
  if (!isOpen.value) {
    emit('leave');
    return;
  }
  await nextTick();
  itemAt(docks.findIndex(({ position }) => position === props.position))?.focus();
}

function pick(position: ShelfPosition): void {
  isOpen.value = false;
  emit('leave');
  emit('change', position);
}

function keyDown(event: KeyboardEvent): void {
  const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (event.key !== 'Escape' && by === undefined) return;
  event.preventDefault();
  event.stopPropagation();
  if (by === undefined) {
    isOpen.value = false;
    button.value?.focus();
    return;
  }
  const at = items.value?.findIndex((item) => item === document.activeElement) ?? 0;
  itemAt((at + by) % docks.length)?.focus();
}

function pressedOutside({ target }: Event): void {
  if (target instanceof Node && root.value?.contains(target)) return;
  isOpen.value = false;
  emit('leave');
}

function focusLeft({ relatedTarget }: FocusEvent): void {
  if (relatedTarget instanceof Node && !root.value?.contains(relatedTarget)) isOpen.value = false;
}

const stopListening = (): void => window.removeEventListener('pointerdown', pressedOutside, true);

watch(isOpen, (open) => {
  if (open) window.addEventListener('pointerdown', pressedOutside, true);
  else stopListening();
});
onBeforeUnmount(stopListening);
</script>

<template>
  <div ref="root" class="dock" data-region @focusout="focusLeft">
    <button
      ref="button"
      type="button"
      tabindex="0"
      class="dock__button"
      aria-haspopup="menu"
      :aria-expanded="isOpen"
      :aria-disabled="moving || undefined"
      :aria-label="t('shelf.position')"
      :title="t('shelf.position')"
      @mousedown.prevent
      @click="toggle"
    >
      <Icon :name="icons[position]" :size="18" />
    </button>
    <div
      v-if="isOpen"
      class="dock__menu"
      role="menu"
      :aria-label="t('shelf.position')"
      @keydown="keyDown"
    >
      <button
        v-for="dock in docks"
        ref="items"
        :key="dock.position"
        type="button"
        tabindex="0"
        class="dock__item"
        role="menuitemradio"
        :aria-checked="dock.position === position"
        @click="pick(dock.position)"
      >
        <Icon :name="dock.icon" :size="16" />
        <span class="dock__label">{{ t(dock.labelKey) }}</span>
        <Icon v-if="dock.position === position" name="check" :size="14" />
      </button>
    </div>
  </div>
</template>

<style scoped>
.dock {
  position: relative;
  flex: none;
}

.dock__button {
  display: grid;
  place-items: center;
  inline-size: var(--hit-36);
  block-size: var(--hit-36);
  padding: 0;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-8);
  background: var(--surface-control);
  cursor: pointer;
}

.dock__button:hover,
.dock__button[aria-expanded='true'],
.dock__item:hover {
  background: var(--surface-selected);
}

.dock__button[aria-disabled='true'] {
  background: var(--surface-control);
  color: var(--text-disabled);
  cursor: default;
}

.dock__menu {
  position: absolute;
  z-index: 2;
  inset-block-start: calc(100% + 4px);
  inset-inline-end: 0;
  inline-size: max-content;
  min-inline-size: 140px;
  padding: 4px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-10);
  background: var(--surface-control);
  box-shadow: var(--shadow-toolbar);
}

.dock__item {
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

.dock__item:focus-visible {
  outline-offset: -2px;
}

.dock__label {
  flex: 1;
}
</style>
