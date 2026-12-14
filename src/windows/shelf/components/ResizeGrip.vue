<script setup lang="ts">
import { computed, shallowRef } from 'vue';
import { useI18n } from 'vue-i18n';
import type { ShelfPosition } from '../../../ipc/types';

const props = defineProps<{ position: ShelfPosition; value: number; min: number; max: number }>();

const emit = defineEmits<{ resize: [size: number]; commit: [size: number] }>();

const STEP = 10;
const BIG_STEP = 50;

interface Direction {
  isInline: boolean;
  sign: 1 | -1;
  bigger: string;
  smaller: string;
}

const directions: Record<ShelfPosition, Direction> = {
  bottom: { isInline: false, sign: -1, bigger: 'ArrowUp', smaller: 'ArrowDown' },
  top: { isInline: false, sign: 1, bigger: 'ArrowDown', smaller: 'ArrowUp' },
  left: { isInline: true, sign: 1, bigger: 'ArrowRight', smaller: 'ArrowLeft' },
  right: { isInline: true, sign: -1, bigger: 'ArrowLeft', smaller: 'ArrowRight' },
};

const { t } = useI18n();

const drag = shallowRef<{ from: number; size: number } | null>(null);
const direction = computed(() => directions[props.position]);
let changed: number | null = null;

function change(wanted: number): void {
  const size = Math.min(props.max, Math.max(props.min, Math.round(wanted)));
  if (size === (changed ?? props.value)) return;
  changed = size;
  emit('resize', size);
}

function finish(): void {
  drag.value = null;
  if (changed === null) return;
  const size = changed;
  changed = null;
  emit('commit', size);
}

const along = (event: PointerEvent): number =>
  direction.value.isInline ? event.screenX : event.screenY;

function grab(event: PointerEvent): void {
  if (event.button !== 0 || !event.isPrimary) return;
  (event.currentTarget as Element).setPointerCapture(event.pointerId);
  drag.value = { from: along(event), size: props.value };
}

function pull(event: PointerEvent): void {
  if (!drag.value) return;
  const { from, size } = drag.value;
  change(size + direction.value.sign * (along(event) - from));
}

function keyDown(event: KeyboardEvent): void {
  const { key, shiftKey, altKey, metaKey, ctrlKey } = event;
  if (altKey || metaKey || ctrlKey || !key.startsWith('Arrow')) return;
  event.preventDefault();
  event.stopPropagation();
  const { bigger, smaller } = direction.value;
  if (key !== bigger && key !== smaller) return;
  const step = shiftKey ? BIG_STEP : STEP;
  change((changed ?? props.value) + (key === bigger ? step : -step));
}
</script>

<template>
  <div
    class="grip"
    :class="[`grip--${position}`, { 'grip--dragged': drag }]"
    role="separator"
    tabindex="0"
    data-region
    :aria-label="t('shelf.resize')"
    :aria-orientation="direction.isInline ? 'vertical' : 'horizontal'"
    :aria-valuenow="Math.round(value)"
    :aria-valuemin="Math.round(min)"
    :aria-valuemax="Math.round(max)"
    :aria-valuetext="`${Math.round(value)} px`"
    @mousedown.prevent
    @pointerdown="grab"
    @pointermove="pull"
    @pointerup="finish"
    @pointercancel="finish"
    @lostpointercapture="finish"
    @keydown="keyDown"
    @keyup="finish"
    @blur="finish"
  >
    <span class="grip__bar" />
  </div>
</template>

<style scoped>
.grip {
  position: absolute;
  z-index: 1;
  display: grid;
  place-items: center;
  touch-action: none;
}

.grip--bottom,
.grip--top {
  inset-inline: 0;
  block-size: 10px;
  cursor: ns-resize;
}

.grip--bottom {
  inset-block-start: 0;
}

.grip--top {
  inset-block-end: 0;
}

.grip--left,
.grip--right {
  inset-block: 0;
  inline-size: 10px;
  cursor: ew-resize;
}

.grip--left {
  inset-inline-end: 0;
}

.grip--right {
  inset-inline-start: 0;
}

.grip__bar {
  inline-size: 44px;
  block-size: 4px;
  border-radius: var(--r-2);
  background: var(--grip);
}

.grip--left .grip__bar,
.grip--right .grip__bar {
  inline-size: 4px;
  block-size: 44px;
}

.grip:hover .grip__bar {
  background: var(--text-muted);
}

.grip:focus-visible {
  outline-offset: -2px;
}

.grip:focus-visible .grip__bar,
.grip--dragged .grip__bar {
  background: var(--color-accent);
}
</style>
