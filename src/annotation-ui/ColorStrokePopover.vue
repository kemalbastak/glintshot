<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, shallowRef, useId, useTemplateRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { PALETTE, STROKE_PX, isHexColor, type Box, type StrokeLevel } from '../annotation';
import { placeToolbar } from '../windows/overlay/selection/placement';
import { pxStyle } from '../windows/overlay/use-overlay';

const props = defineProps<{ color: string; stroke: StrokeLevel; monitor: Box }>();

const emit = defineEmits<{ color: [hex: string]; stroke: [stroke: StrokeLevel] }>();

const { t } = useI18n();
const root = useTemplateRef<HTMLElement>('root');
const trigger = useTemplateRef<HTMLButtonElement>('trigger');
const panel = useTemplateRef<HTMLElement>('panel');
const open = shallowRef(false);
const position = shallowRef(pxStyle({ x: 0, y: 0 }));
const draft = shallowRef(props.color);
const invalid = shallowRef(false);
const errorId = useId();

const colorNames = Object.keys(PALETTE) as Array<keyof typeof PALETTE>;
const strokes = Object.keys(STROKE_PX) as StrokeLevel[];
const steps: Readonly<Record<string, number>> = {
  ArrowRight: 1,
  ArrowDown: 1,
  ArrowLeft: -1,
  ArrowUp: -1,
};

const colorValue = (hex: string): number => parseInt(hex.slice(1), 16);
const current = computed(() =>
  colorNames.find((name) => colorValue(PALETTE[name]) === colorValue(props.color)),
);

watch(
  () => props.color,
  (color) => {
    draft.value = color;
    invalid.value = false;
  },
);

function controls(): HTMLElement[] {
  return [...(panel.value?.querySelectorAll<HTMLElement>('button, input') ?? [])];
}

function pressedOutside(event: PointerEvent): void {
  if (event.target instanceof Node && root.value?.contains(event.target)) return;
  close();
}

function focusLeft(event: FocusEvent): void {
  if (event.relatedTarget instanceof Node && !root.value?.contains(event.relatedTarget)) close();
}

async function show(): Promise<void> {
  draft.value = props.color;
  invalid.value = false;
  open.value = true;
  document.addEventListener('pointerdown', pressedOutside, true);
  await nextTick();
  if (!trigger.value || !panel.value) return;
  const { x, y, width, height } = trigger.value.getBoundingClientRect();
  const size = { width: panel.value.offsetWidth, height: panel.value.offsetHeight };
  position.value = pxStyle(placeToolbar({ x, y, width, height }, size, props.monitor, 12));
  const selected = panel.value.querySelector<HTMLElement>('[data-color][aria-pressed="true"]');
  (selected ?? controls()[0])?.focus({ preventScroll: true });
}

function close(): void {
  open.value = false;
  document.removeEventListener('pointerdown', pressedOutside, true);
}

function toggle(): void {
  if (open.value) close();
  else void show();
}

function dismiss(): void {
  close();
  trigger.value?.focus({ preventScroll: true });
}

function commitHex(): void {
  invalid.value = !isHexColor(draft.value);
  if (invalid.value || colorValue(draft.value) === colorValue(props.color)) return;
  emit('color', draft.value);
}

function moveFocus(event: KeyboardEvent): void {
  const step = steps[event.key];
  if (step === undefined) return;
  const horizontal = event.key === 'ArrowLeft' || event.key === 'ArrowRight';
  if (horizontal && event.target instanceof HTMLInputElement) return;
  event.preventDefault();
  const items = controls();
  const index = items.findIndex((item) => item === event.target);
  if (index < 0) return;
  items[(index + step + items.length) % items.length]?.focus({ preventScroll: true });
}

function onKeydown(event: KeyboardEvent): void {
  if (!open.value) return;
  event.stopPropagation();
  if (event.isComposing) return;
  if (event.key === 'Escape') {
    event.preventDefault();
    dismiss();
  } else {
    moveFocus(event);
  }
}

onBeforeUnmount(close);
</script>

<template>
  <div ref="root" class="color-stroke" @keydown="onKeydown" @focusout="focusLeft">
    <button
      ref="trigger"
      type="button"
      tabindex="0"
      class="trigger"
      :aria-label="t('overlay.colorStroke')"
      :aria-expanded="open"
      @click="toggle"
      @keydown.enter.prevent.stop="toggle"
    >
      <span class="dot" :style="{ background: color }" />
    </button>
    <div v-if="open" ref="panel" class="panel" :style="position">
      <div class="row" role="group" :aria-label="t('popover.colors')">
        <button
          v-for="name in colorNames"
          :key="name"
          type="button"
          tabindex="0"
          class="option swatch"
          data-color
          :aria-label="t(`color.${name}`)"
          :aria-pressed="current === name"
          @click="emit('color', PALETTE[name])"
        >
          <span class="swatch__fill" :style="{ background: PALETTE[name] }" />
        </button>
      </div>
      <input
        v-model="draft"
        class="hex"
        type="text"
        maxlength="7"
        autocomplete="off"
        spellcheck="false"
        :aria-label="t('popover.customHex')"
        :aria-invalid="invalid"
        :aria-describedby="invalid ? errorId : undefined"
        @keydown.enter.prevent="commitHex"
        @change="commitHex"
      />
      <p v-if="invalid" :id="errorId" class="hex-error">{{ t('popover.hexInvalid') }}</p>
      <div class="row" role="group" :aria-label="t('popover.stroke')">
        <button
          v-for="level in strokes"
          :key="level"
          type="button"
          tabindex="0"
          class="option"
          :aria-label="t(`stroke.${level}`)"
          :aria-pressed="stroke === level"
          @click="emit('stroke', level)"
        >
          <span class="bar" :style="{ height: `${STROKE_PX[level]}px` }" />
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.trigger,
.option {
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
  cursor: pointer;
}

.trigger:hover,
.trigger[aria-expanded='true'],
.option:hover,
.option[aria-pressed='true']:not(.swatch) {
  background: var(--surface-selected);
}

.dot {
  inline-size: 18px;
  block-size: 18px;
  border: 2px solid var(--handle-fill);
  border-radius: 50%;
}

.panel {
  position: fixed;
  z-index: 1;
  display: grid;
  gap: 8px;
  padding: 10px;
  border: 1px solid var(--border-panel);
  border-radius: var(--r-12);
  background: var(--surface-panel);
  box-shadow: var(--shadow-toolbar);
}

.row {
  display: flex;
  gap: 2px;
}

.swatch__fill {
  inline-size: 24px;
  block-size: 24px;
  border: 1px solid var(--swatch-ring);
  border-radius: 50%;
}

.swatch[aria-pressed='true'] .swatch__fill {
  border-color: transparent;
  box-shadow: 0 0 0 2px var(--handle-fill);
}

.hex {
  inline-size: 100%;
  min-block-size: var(--hit-36);
  padding-inline: 10px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-6);
  background: var(--surface-control);
  color: var(--text-primary);
  font-family: var(--font-mono);
  font-size: 12px;
}

.hex[aria-invalid='true'] {
  border-color: var(--danger-text);
}

.hex-error {
  margin: 0;
  color: var(--danger-text);
  font-size: 12px;
}

.bar {
  inline-size: 20px;
  border-radius: var(--r-pill);
  background: var(--text-primary);
}
</style>
