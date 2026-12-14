<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, useTemplateRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { usePlatform } from '../platform';
import ListNotice from './components/ListNotice.vue';
import ResizeGrip from './components/ResizeGrip.vue';
import ShelfActions from './components/ShelfActions.vue';
import ShelfHeader from './components/ShelfHeader.vue';
import ShelfList from './components/ShelfList.vue';
import { actionFor, type KeyContext } from './keys';
import { turnRegion } from './regions';
import { useShelf } from './use-shelf';

const COMPOSITION_KEY_CODE = 229;
const ACTIONS_FROM_HEIGHT = 260;

const { t } = useI18n();
const platform = usePlatform();
const panel = useTemplateRef<HTMLElement>('panel');
const header = useTemplateRef('header');
const {
  isOpen,
  isLeaving,
  isMoving,
  isPaused,
  opening,
  motion,
  frame,
  orientation,
  section,
  query,
  items,
  total,
  revision,
  selectedId,
  selected,
  listState,
  revealed,
  statuses,
  isNumbered,
  now,
  error,
  announcement,
  select,
  search,
  showSection,
  setPosition,
  resize,
  commitSize,
  pasteId,
  pressStateButton,
  showFiles,
  loadMore,
  run,
  release,
  dropNumbers,
} = useShelf(panel);

const position = computed(() => frame.value?.position ?? 'bottom');
const isLow = computed(
  () =>
    orientation.value === 'horizontal' &&
    frame.value !== null &&
    frame.value.size < ACTIONS_FROM_HEIGHT,
);

const focusSearch = (): void => header.value?.focusSearch();

function focusOf(target: EventTarget | null): KeyContext['focus'] {
  if (target instanceof HTMLInputElement) return 'search';
  return target instanceof Element && target.closest('button') ? 'button' : 'other';
}

function keyDown(event: KeyboardEvent): void {
  if (!isOpen.value || isLeaving.value || event.keyCode === COMPOSITION_KEY_CODE) return;
  dropNumbers();
  const focus = focusOf(event.target);
  const action = actionFor(event, { platform, orientation: orientation.value, focus });
  if (!action) return;
  if (action.kind === 'type') {
    focusSearch();
    return;
  }
  event.preventDefault();
  if (action.kind === 'region') {
    if (panel.value) turnRegion(panel.value, action.by);
    return;
  }
  run(action);
}

function keyUp({ key }: KeyboardEvent): void {
  if (key === 'Alt' || key === 'Meta' || key === 'Control') release();
}

watch(opening, focusSearch, { flush: 'post' });
watch(error, () => {
  if (document.activeElement?.closest('.actions')) focusSearch();
});

onMounted(() => {
  window.addEventListener('keydown', keyDown);
  window.addEventListener('keyup', keyUp);
  window.addEventListener('blur', release);
});
onBeforeUnmount(() => {
  window.removeEventListener('keydown', keyDown);
  window.removeEventListener('keyup', keyUp);
  window.removeEventListener('blur', release);
});
</script>

<template>
  <div
    v-if="isOpen"
    :key="opening"
    class="shelf"
    :class="[`shelf--${orientation}`, `shelf--${position}`]"
    role="dialog"
    :aria-label="t('shelf.title')"
    :inert="isLeaving"
  >
    <div ref="panel" class="shelf__panel" :class="`shelf__panel--${motion}`">
      <ShelfHeader
        ref="header"
        :section="section"
        :query="query"
        :position="position"
        :paused="isPaused"
        :moving="isMoving"
        :selected-id="selectedId"
        :has-list="listState === null"
        @section="showSection"
        @query="search"
        @position="setPosition"
      />
      <ResizeGrip
        v-if="frame"
        :position="frame.position"
        :value="frame.size"
        :min="frame.min"
        :max="frame.max"
        @resize="resize"
        @commit="commitSize"
      />
      <ListNotice
        v-if="listState"
        :state="listState"
        :orientation="orientation"
        @press="pressStateButton"
      />
      <ShelfList
        v-else
        :items="items"
        :total="total"
        :selected-id="selectedId"
        :orientation="orientation"
        :revealed="revealed"
        :statuses="statuses"
        :numbered="isNumbered"
        :now="now"
        :revision="revision"
        @select="select"
        @paste="pasteId"
        @more="loadMore"
        @files="showFiles"
      />
      <ShelfActions
        v-if="!isLow || error"
        class="shelf__actions"
        :item="selected"
        :error="error"
        :orientation="orientation"
        :overlay="isLow"
        @press="run"
      />
    </div>
    <div class="shelf__live" role="status">
      <span v-if="announcement" :key="announcement.id">{{ announcement.text }}</span>
    </div>
  </div>
</template>

<style>
html,
body {
  overflow: hidden;
  background: transparent;
}
</style>

<style scoped>
.shelf {
  --away-x: 0;
  --away-y: 24px;

  position: fixed;
  inset: 0;
  overflow: hidden;
  container: shelf / inline-size;
}

.shelf--top {
  --away-y: -24px;
}

.shelf--left {
  --away-x: -24px;
  --away-y: 0;
}

.shelf--right {
  --away-x: 24px;
  --away-y: 0;
}

.shelf__panel {
  position: relative;
  display: flex;
  flex-direction: column;
  block-size: 100%;
  overflow: hidden;
  border: 1px solid var(--border-panel);
  border-radius: var(--r-16);
  background: var(--surface-panel);
  transition: var(--motion-in) var(--motion-ease);
  transition-property: opacity, transform;
}

.shelf__panel--away,
.shelf__panel--out {
  opacity: 0;
  transform: translate(var(--away-x), var(--away-y));
}

.shelf__panel--away {
  transition: none;
}

.shelf__panel--out {
  transition-duration: var(--motion-out);
}

.shelf--horizontal .shelf__panel {
  gap: 8px;
  padding-block: 10px 4px;
}

.shelf--horizontal .shelf__actions {
  margin-block-start: -4px;
}

.shelf--vertical .shelf__panel {
  gap: 12px;
  padding: 16px;
}

.shelf--left .shelf__panel {
  padding-inline-end: 20px;
}

.shelf--right .shelf__panel {
  padding-inline-start: 20px;
}

.shelf__live {
  position: absolute;
  inline-size: 1px;
  block-size: 1px;
  overflow: hidden;
  clip-path: inset(50%);
  white-space: nowrap;
}

@media (prefers-reduced-motion: reduce) {
  .shelf__panel {
    transition: none;
  }

  .shelf__panel--away,
  .shelf__panel--out {
    opacity: 1;
    transform: none;
  }
}
</style>
