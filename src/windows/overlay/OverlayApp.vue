<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import type { Box } from '../../annotation';
import { isField } from '../../annotation-ui/keys';
import { sizeLabelValues } from '../../annotation-ui/placement';
import Crosshair from './components/Crosshair.vue';
import ErrorBanner from './components/ErrorBanner.vue';
import HintPill from './components/HintPill.vue';
import InlineToolbar from './components/InlineToolbar.vue';
import Loupe from './components/Loupe.vue';
import ReadingPill from './components/ReadingPill.vue';
import SelectionChrome from './components/SelectionChrome.vue';
import SizeLabel from './components/SizeLabel.vue';
import TextToolbar from './components/TextToolbar.vue';
import WindowHighlight from './components/WindowHighlight.vue';
import type { OverlaySession } from './session';
import { useOverlay } from './use-overlay';

const props = defineProps<{ session: OverlaySession }>();

const stage = useTemplateRef<HTMLElement>('stage');
const { t } = useI18n();
const {
  capture,
  snapshot,
  selection,
  pointer,
  error,
  intent,
  reading,
  hoveredWindow,
  keyboard,
  phase,
} = useOverlay(props.session);

function toCss(rect: Box | null): Box | null {
  const scale = capture.value?.scale;
  if (!rect || !scale) return null;
  return {
    x: rect.x / scale,
    y: rect.y / scale,
    width: rect.width / scale,
    height: rect.height / scale,
  };
}

const cssRect = computed(() => toCss(selection.value.rect));
const toolbarRect = computed(() =>
  phase.value === 'selected' && !reading.value ? cssRect.value : null,
);
const highlight = computed(() => toCss(hoveredWindow.value));
const crosshair = computed(() => {
  const at = keyboard.value?.at;
  const scale = capture.value?.scale;
  return at && scale ? { x: at.x / scale, y: at.y / scale } : null;
});
const status = computed(() => {
  const place = keyboard.value?.window;
  if (place) return t('overlay.status.window', { ...place });
  const { rect } = selection.value;
  if (!rect || (!keyboard.value && phase.value !== 'selected')) return '';
  const { w: width, h: height } = sizeLabelValues(rect);
  return t('overlay.status.size', { width, height });
});

function keepFocus(event: MouseEvent): void {
  if (!isField(event.target)) event.preventDefault();
}

function onPointerDown(event: PointerEvent): void {
  if (event.button !== 0 || isField(event.target)) return;
  stage.value?.setPointerCapture(event.pointerId);
  props.session.pointerDown(event);
}

const onKeydown = (event: KeyboardEvent): void => props.session.keyDown(event);

onMounted(() => {
  stage.value?.appendChild(props.session.root);
  window.addEventListener('keydown', onKeydown);
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown);
  props.session.root.remove();
});
</script>

<template>
  <div class="overlay" @contextmenu.prevent @mousedown="keepFocus">
    <div
      ref="stage"
      class="stage"
      @pointerdown="onPointerDown"
      @pointermove="session.pointerMove($event)"
      @pointerup="session.pointerUp($event)"
      @pointercancel="session.pointerCancel()"
      @pointerleave="session.pointerLeave()"
    />
    <template v-if="capture">
      <WindowHighlight v-if="highlight" :rect="highlight" :monitor="capture.monitor" />
      <SelectionChrome v-else :rect="cssRect" :monitor="capture.monitor" />
      <SizeLabel
        v-if="selection.rect && !highlight"
        :selection="selection.rect"
        :scale="capture.scale"
        :monitor="capture.monitor"
      />
      <Loupe
        v-if="pointer && !highlight"
        :phase="selection.phase"
        :point="pointer"
        :scale="capture.scale"
        :monitor="capture.monitor"
        :source="capture.source"
      />
      <Crosshair v-if="crosshair" :at="crosshair" :monitor="capture.monitor" />
      <div v-if="!reading" class="status" role="status">{{ status }}</div>
      <HintPill v-if="!reading" :phase="phase" :platform="capture.platform" :intent="intent" />
      <ReadingPill
        v-if="cssRect && reading === 'here'"
        :selection="cssRect"
        :monitor="capture.monitor"
        @cancel="session.cancel()"
      />
      <TextToolbar
        v-else-if="toolbarRect && intent === 'text'"
        :selection="toolbarRect"
        :monitor="capture.monitor"
        @cancel="session.cancel()"
        @finish="session.finish($event)"
      />
      <InlineToolbar
        v-else-if="toolbarRect"
        :selection="toolbarRect"
        :monitor="capture.monitor"
        :snapshot="snapshot"
        @cancel="session.cancel()"
        @tool="session.toggleTool($event)"
        @color="session.setColor($event)"
        @stroke-input="session.previewStroke($event)"
        @stroke="session.setStroke($event)"
        @arrow-style="session.setArrowStyle($event)"
        @undo="session.undo()"
        @finish="session.finish($event)"
      />
      <ErrorBanner v-if="error" :error="error" />
    </template>
  </div>
</template>

<style>
html,
body {
  background: transparent;
}

.overlay {
  position: fixed;
  inset: 0;
  overflow: hidden;
  -webkit-user-select: none;
  user-select: none;
}

.overlay :is(input, textarea) {
  -webkit-user-select: text;
  user-select: text;
}

.overlay .stage {
  position: absolute;
  inset: 0;
  touch-action: none;
}

.overlay .status {
  position: absolute;
  inline-size: 1px;
  block-size: 1px;
  overflow: hidden;
  clip-path: inset(50%);
  white-space: nowrap;
}
</style>
