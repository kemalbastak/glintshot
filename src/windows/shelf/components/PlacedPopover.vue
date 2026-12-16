<script setup lang="ts">
import { onBeforeUnmount, onMounted, onUpdated, useTemplateRef } from 'vue';
import { clampStart } from '../../../annotation-ui/placement';

const props = defineProps<{ anchor: Element | null; over?: boolean }>();

const emit = defineEmits<{ dismiss: []; lost: [] }>();

const EDGE = 8;
const GAP = 4;

const box = useTemplateRef<HTMLElement>('box');
let isOver = false;

function place(): void {
  const node = box.value;
  const room = node?.offsetParent?.getBoundingClientRect();
  if (!node || !room) return;
  const { width, height } = node.getBoundingClientRect();
  const at = props.anchor?.getBoundingClientRect() ?? room;
  const [x, y] = props.over ? [at.left + EDGE, at.top + EDGE] : [at.left, at.bottom + GAP];
  const left = clampStart(x - room.left, width, EDGE, room.width - 2 * EDGE);
  const top = clampStart(y - room.top, height, EDGE, room.height - 2 * EDGE);
  Object.assign(node.style, { left: `${left}px`, top: `${top}px` });
}

function dismiss(): void {
  if (isOver) return;
  isOver = true;
  emit('dismiss');
}

function focusLeft({ relatedTarget }: FocusEvent): void {
  if (!(relatedTarget instanceof Node)) {
    dismiss();
    return;
  }
  if (isOver || box.value?.contains(relatedTarget)) return;
  isOver = true;
  emit('lost');
}

function keepFocus(event: MouseEvent): void {
  if (!(event.target instanceof HTMLInputElement)) event.preventDefault();
}

function pressedOutside({ target }: Event): void {
  const isInside = [box.value, props.anchor].some(
    (part) => target instanceof Node && part?.contains(target),
  );
  if (!isInside) dismiss();
}

onMounted(() => {
  place();
  window.addEventListener('pointerdown', pressedOutside, true);
});
onUpdated(place);
onBeforeUnmount(() => {
  isOver = true;
  window.removeEventListener('pointerdown', pressedOutside, true);
});
</script>

<template>
  <div ref="box" class="popover" @focusout="focusLeft" @mousedown="keepFocus">
    <slot />
  </div>
</template>

<style scoped>
.popover {
  position: absolute;
  z-index: 2;
  inline-size: max-content;
  min-inline-size: 140px;
  max-inline-size: min(280px, calc(100% - 16px));
  max-block-size: calc(100% - 16px);
  padding: 4px;
  overflow-y: auto;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-10);
  background: var(--surface-control);
  box-shadow: var(--shadow-toolbar);
}
</style>
