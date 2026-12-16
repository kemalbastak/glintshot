<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, shallowRef, useTemplateRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import type { ShelfFileStatus, ShelfItem } from '../../../ipc/types';
import { rowHeight } from '../card-facts';
import type { Orientation } from '../keys';
import { spanOf, startsOf, windowOf, type ItemSize, type Span } from '../virtual';
import ShelfCard from './ShelfCard.vue';

const props = defineProps<{
  items: readonly ShelfItem[];
  total: number;
  selectedId: number | null;
  orientation: Orientation;
  revealed: { id: number; text: string } | null;
  statuses: ReadonlyMap<number, ShelfFileStatus>;
  queue: ReadonlyMap<number, number>;
  numbered: boolean;
  now: number;
  revision: number;
}>();

const emit = defineEmits<{
  select: [id: number];
  paste: [id: number];
  more: [];
  files: [ids: number[]];
}>();

const MIN_SIDE = 160;
const MAX_SIDE = 280;
const CARD_GAP = 12;
const ROW_GAP = 8;
const INLINE_PADDING = 16;
const OVERSCAN = 4;
const NUMBERED_ITEMS = 9;

const { t } = useI18n();
const box = useTemplateRef<HTMLElement>('box');
const offset = shallowRef(0);
const size = shallowRef({ width: 0, height: 0 });

const isRow = computed(() => props.orientation === 'vertical');
const gap = computed(() => (isRow.value ? ROW_GAP : CARD_GAP));
const padding = computed(() => (isRow.value ? 0 : INLINE_PADDING));
const viewport = computed(() => (isRow.value ? size.value.height : size.value.width));
const side = computed(() => Math.min(MAX_SIDE, Math.max(MIN_SIDE, size.value.height)));

const sizesOf = (items: readonly ShelfItem[]): ItemSize =>
  isRow.value ? startsOf(items.map(rowHeight), ROW_GAP) : side.value;

const itemSize = computed(() => sizesOf(props.items));

const visible = computed(() =>
  windowOf({
    offset: offset.value - padding.value,
    viewport: viewport.value,
    itemSize: itemSize.value,
    gap: gap.value,
    count: props.items.length,
    overscan: OVERSCAN,
  }),
);

const selectedIndex = computed(() => props.items.findIndex(({ id }) => id === props.selectedId));

const rendered = computed(() => {
  const { first, last } = visible.value;
  const inWindow = props.items
    .slice(first, last + 1)
    .map((item, n) => ({ item, index: first + n, isApart: false }));
  const index = selectedIndex.value;
  const selected = props.items[index];
  if (!selected || (index >= first && index <= last)) return inWindow;
  const apart = { item: selected, index, isApart: true };
  return index < first ? [apart, ...inWindow] : [...inWindow, apart];
});

const spacing = computed(() => {
  const { before, after } = visible.value;
  return isRow.value
    ? { paddingBlockStart: `${before}px`, paddingBlockEnd: `${after}px` }
    : { paddingInlineStart: `${before}px`, paddingInlineEnd: `${after}px` };
});

const renderedFiles = computed(() => {
  if (viewport.value === 0) return [];
  return rendered.value.filter(({ item }) => item.kind === 'file').map(({ item }) => item.id);
});

function place(index: number, item: ShelfItem, isApart: boolean): Record<string, string> {
  const start = `${spanOf(index, itemSize.value, gap.value).start}px`;
  if (isRow.value) {
    return { blockSize: `${rowHeight(item)}px`, ...(isApart && { insetBlockStart: start }) };
  }
  const length = `${side.value}px`;
  return { inlineSize: length, blockSize: length, ...(isApart && { insetInlineStart: start }) };
}

function numberOf(index: number): number | null {
  return props.numbered && index < NUMBERED_ITEMS ? index + 1 : null;
}

function measure(): void {
  const node = box.value;
  if (node) size.value = { width: node.clientWidth, height: node.clientHeight };
}

function readOffset(): void {
  const node = box.value;
  if (node) offset.value = isRow.value ? node.scrollTop : node.scrollLeft;
}

function scrollTo(next: number): void {
  const node = box.value;
  if (!node || next === offset.value) return;
  if (isRow.value) node.scrollTop = next;
  else node.scrollLeft = next;
  readOffset();
}

function showSpan({ start, end }: Span): void {
  const least = end + 2 * padding.value - viewport.value;
  if (offset.value > start) scrollTo(start);
  else if (offset.value < least) scrollTo(least);
}

function showSelected(): void {
  if (selectedIndex.value >= 0) {
    showSpan(spanOf(selectedIndex.value, itemSize.value, gap.value));
  }
}

function keepPlace(before: readonly ShelfItem[], first: number): void {
  const places = new Map(props.items.map(({ id }, index) => [id, index]));
  const anchor = before.slice(first).find(({ id }) => places.has(id));
  const index = anchor && places.get(anchor.id);
  if (index === undefined) return;
  const start = spanOf(first, sizesOf(before), gap.value).start;
  scrollTo(offset.value + spanOf(index, itemSize.value, gap.value).start - start);
}

function firstSeen(items: readonly ShelfItem[]): number {
  return windowOf({
    offset: offset.value - padding.value,
    viewport: viewport.value,
    itemSize: sizesOf(items),
    gap: gap.value,
    count: items.length,
    overscan: 0,
  }).first;
}

function turnWheel(event: WheelEvent): void {
  if (isRow.value || Math.abs(event.deltaY) <= Math.abs(event.deltaX)) return;
  event.preventDefault();
  box.value?.scrollBy({ left: event.deltaY });
  readOffset();
}

const resizes = new ResizeObserver(measure);

onMounted(() => {
  measure();
  if (box.value) resizes.observe(box.value);
});
onBeforeUnmount(() => resizes.disconnect());

watch(
  [() => props.items, () => props.revision],
  ([, revision], [before, earlier]) => {
    if (revision !== earlier) scrollTo(0);
    else keepPlace(before, firstSeen(before));
  },
  { flush: 'post' },
);
watch(() => props.selectedId, showSelected, { flush: 'post' });
watch(
  () => props.orientation,
  () => {
    measure();
    readOffset();
    showSelected();
  },
  { flush: 'post' },
);
watch([() => props.items, () => visible.value.last, viewport], ([items, last, length]) => {
  if (items.length > 0 && length > 0 && last === items.length - 1) emit('more');
});
watch(
  () => renderedFiles.value.join(),
  () => {
    if (renderedFiles.value.length > 0) emit('files', renderedFiles.value);
  },
  { immediate: true },
);
</script>

<template>
  <div
    id="shelf-list"
    ref="box"
    class="list"
    :class="`list--${orientation}`"
    role="listbox"
    :aria-label="t('shelf.title')"
    :aria-orientation="orientation"
    @scroll.passive="readOffset"
    @wheel="turnWheel"
  >
    <div class="list__track" role="presentation" :style="spacing" @mousedown.prevent>
      <ShelfCard
        v-for="{ item, index, isApart } in rendered"
        :key="item.id"
        class="list__item"
        :class="{ 'list__item--apart': isApart }"
        :style="place(index, item, isApart)"
        :item="item"
        :layout="isRow ? 'row' : 'card'"
        :side="side"
        :selected="item.id === selectedId"
        :revealed-text="revealed?.id === item.id ? revealed.text : null"
        :index="numberOf(index)"
        :queued="queue.get(item.id) ?? null"
        :status="statuses.get(item.id) ?? null"
        :now="now"
        :place="index + 1"
        :total="total"
        @click="emit('select', item.id)"
        @dblclick="emit('paste', item.id)"
      />
    </div>
  </div>
</template>

<style scoped>
.list {
  display: flex;
  flex: 1;
  min-block-size: 0;
  min-inline-size: 0;
  -webkit-user-select: none;
  user-select: none;
}

.list--horizontal {
  align-items: center;
  overflow-x: auto;
  overflow-y: hidden;
  padding-inline: 16px;
  scrollbar-width: none;
}

.list--horizontal::-webkit-scrollbar {
  display: none;
}

.list--vertical {
  overflow-x: hidden;
  overflow-y: auto;
}

.list__track {
  position: relative;
  display: flex;
  flex: none;
  gap: 12px;
}

.list--vertical .list__track {
  flex: 1;
  flex-direction: column;
  align-self: flex-start;
  min-inline-size: 0;
  gap: 8px;
}

.list__item {
  flex: none;
}

.list__item--apart {
  position: absolute;
}

.list--vertical .list__item--apart {
  inset-inline: 0;
}
</style>
