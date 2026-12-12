<script setup lang="ts">
import { onBeforeUnmount, onMounted, shallowRef, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import type { Pt } from '../../../annotation';
import { isTextField } from '../../../annotation-ui/keys';
import type { CanvasPointer, EditorSession } from '../session';
import { useCanvasSize } from '../use-editor';

interface GestureLike extends UIEvent {
  readonly scale: number;
  readonly clientX: number;
  readonly clientY: number;
}

const props = defineProps<{ session: EditorSession }>();

const { t } = useI18n();
const canvas = useTemplateRef<HTMLElement>('canvas');
const dropping = shallowRef(false);
let pinchedTo: number | null = null;

useCanvasSize(canvas, (size) => props.session.resize(size));

function local({ clientX, clientY }: { clientX: number; clientY: number }): Pt {
  const { left = 0, top = 0 } = canvas.value?.getBoundingClientRect() ?? {};
  return { x: clientX - left, y: clientY - top };
}

function pointer(event: PointerEvent): CanvasPointer {
  const { button, shiftKey, altKey, metaKey, ctrlKey } = event;
  return { ...local(event), button, shiftKey, altKey, metaKey, ctrlKey };
}

function onPointerDown(event: PointerEvent): void {
  if (isTextField(event.target)) return;
  canvas.value?.focus({ preventScroll: true });
  canvas.value?.setPointerCapture(event.pointerId);
  props.session.pointerDown(pointer(event));
}

function onWheel(event: WheelEvent): void {
  const zooms = event.ctrlKey || event.metaKey;
  if (zooms && pinchedTo !== null) return;
  const { deltaX, deltaY, deltaMode } = event;
  props.session.wheel({ ...local(event), deltaX, deltaY, deltaMode, zooms });
}

function onPinchStart(event: Event): void {
  event.preventDefault();
  pinchedTo = 1;
}

function onPinch(event: Event): void {
  event.preventDefault();
  const { scale, clientX, clientY } = event as GestureLike;
  if (pinchedTo === null || !(scale > 0)) return;
  props.session.pinch(scale / pinchedTo, local({ clientX, clientY }));
  pinchedTo = scale;
}

function onPinchEnd(event: Event): void {
  event.preventDefault();
  pinchedTo = null;
}

const isImage = ({ type }: File): boolean => type.startsWith('image/');

function onDragOver({ dataTransfer }: DragEvent): void {
  if (!dataTransfer?.types.includes('Files')) return;
  dataTransfer.dropEffect = 'copy';
  dropping.value = true;
}

function onDrop({ dataTransfer }: DragEvent): void {
  dropping.value = false;
  const files = [...(dataTransfer?.files ?? [])];
  const file = files.find(isImage) ?? files[0];
  if (file) void props.session.insertFile(file);
}

function onPaste(event: ClipboardEvent): void {
  if (isTextField(event.target)) return;
  const items = [...(event.clipboardData?.items ?? [])];
  const pasted = items.filter(({ kind }) => kind === 'file').map((item) => item.getAsFile());
  const file = pasted.find((candidate) => candidate !== null && isImage(candidate));
  if (!file) return;
  event.preventDefault();
  void props.session.insertFile(file);
}

onMounted(() => {
  const element = canvas.value;
  element?.prepend(props.session.root);
  element?.addEventListener('gesturestart', onPinchStart);
  element?.addEventListener('gesturechange', onPinch);
  element?.addEventListener('gestureend', onPinchEnd);
  document.addEventListener('paste', onPaste);
});

onBeforeUnmount(() => {
  document.removeEventListener('paste', onPaste);
  props.session.root.remove();
});
</script>

<template>
  <div
    ref="canvas"
    class="canvas"
    role="region"
    tabindex="0"
    :aria-label="t('editor.canvas')"
    @pointerdown="onPointerDown"
    @pointermove="session.pointerMove(pointer($event))"
    @pointerup="session.pointerUp(pointer($event))"
    @pointercancel="session.pointerCancel()"
    @wheel.prevent="onWheel"
    @dragover.prevent="onDragOver"
    @drop.prevent="onDrop"
  >
    <div v-if="dropping" class="drop-hint" data-test="drop-hint" @dragleave="dropping = false">
      <span class="drop-hint__text">{{ t('editor.dropImage') }}</span>
    </div>
  </div>
</template>

<style scoped>
.canvas {
  position: absolute;
  inset: 0;
  overflow: hidden;
  background: var(--surface-canvas);
  touch-action: none;
}

.canvas:focus-visible {
  outline-offset: -2px;
}

.drop-hint {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
  border: 2px dashed var(--color-accent);
  background: var(--scrim);
}

.drop-hint__text {
  padding-block: 10px;
  padding-inline: 16px;
  border-radius: var(--r-12);
  background: var(--surface-panel);
  color: var(--text-primary);
  pointer-events: none;
}
</style>
