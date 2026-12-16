<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, useTemplateRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { usePlatform } from '../platform';
import ListNotice from './components/ListNotice.vue';
import PreviewPane from './components/PreviewPane.vue';
import ResizeGrip from './components/ResizeGrip.vue';
import SectionMenu from './components/SectionMenu.vue';
import ShelfActions from './components/ShelfActions.vue';
import ShelfHeader from './components/ShelfHeader.vue';
import ShelfList from './components/ShelfList.vue';
import { actionFor, isComposed, type KeyContext } from './keys';
import { nameOf } from './list-state';
import { turnRegion } from './regions';
import { useShelf } from './use-shelf';

const ACTIONS_FROM_HEIGHT = 260;
const PRESSED_BY_KEYS = 'button, a[href], [role^="menuitem"]';

const { t } = useI18n();
const platform = usePlatform();
const panel = useTemplateRef<HTMLElement>('panel');
const header = useTemplateRef('header');
const pane = useTemplateRef('pane');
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
  sections,
  naming,
  nameError,
  startNaming,
  stopNaming,
  saveName,
  moveSection,
  deleteSection,
  isAssigning,
  assign,
  stopAssigning,
  query,
  items,
  total,
  revision,
  selectedId,
  selected,
  listState,
  revealed,
  statuses,
  queue,
  queuePlaces,
  hasQueueShortcut,
  clearQueue,
  pasteNextQueued,
  isNumbered,
  now,
  error,
  announcement,
  place,
  isPreviewOpen,
  previewContent,
  previewPicture,
  previewStatus,
  settlePicture,
  openSettings,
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

const dockSize = computed(() =>
  frame.value === null ? {} : { '--dock-size': `${frame.value.size}px` },
);

const sectionName = computed(() => {
  const user = selected.value?.section ?? null;
  return user === null ? null : nameOf({ user }, sections.value, t) || null;
});

const focusSearch = (): void => header.value?.focusSearch();
const cardOf = (id: number): HTMLElement | null => document.getElementById(`shelf-item-${id}`);

function dropAssigning(): void {
  stopAssigning();
  focusSearch();
}

function pickSection(next: number | null): void {
  focusSearch();
  assign(next);
}

function nameForItem(item: number): void {
  stopAssigning();
  startNaming({ section: null, item });
}

function focusOf(target: EventTarget | null): KeyContext['focus'] {
  if (!(target instanceof HTMLElement)) return 'other';
  if (target === header.value?.search) return 'search';
  if (target.isContentEditable || target.matches('input, textarea')) return 'field';
  return target.closest(PRESSED_BY_KEYS) ? 'button' : 'other';
}

function hasSelection(): boolean {
  const selection = document.getSelection();
  if (!selection || selection.isCollapsed) return false;
  const root: unknown = pane.value?.$el;
  return root instanceof Element && root.contains(selection.anchorNode);
}

function keepFocus(): void {
  const { activeElement } = document;
  if (activeElement === document.body || activeElement?.closest('[inert]')) focusSearch();
}

function keyDown(event: KeyboardEvent): void {
  if (!isOpen.value || isLeaving.value || isComposed(event)) return;
  dropNumbers();
  const action = actionFor(event, {
    platform,
    orientation: orientation.value,
    focus: focusOf(event.target),
    hasQuery: query.value !== '',
    isPreview: isPreviewOpen.value,
  });
  if (!action || (action.kind === 'copyText' && hasSelection())) return;
  if (action.kind === 'type') {
    focusSearch();
    return;
  }
  event.preventDefault();
  if (action.kind === 'leaveField') {
    if (event.target instanceof HTMLElement) event.target.blur();
    return;
  }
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
  if (document.activeElement?.closest('.shelf__actions')) focusSearch();
});
watch([isPreviewOpen, selectedId, naming, queue], keepFocus, { flush: 'post' });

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
    :class="[`shelf--${orientation}`, `shelf--${position}`, { 'shelf--preview': isPreviewOpen }]"
    :style="dockSize"
    role="dialog"
    :aria-label="t('shelf.title')"
    :inert="isLeaving"
  >
    <div ref="panel" class="shelf__panel" :class="`shelf__panel--${motion}`">
      <div class="shelf__dock">
        <div class="shelf__body">
          <ShelfHeader
            ref="header"
            :section="section"
            :sections="sections"
            :naming="naming"
            :name-error="nameError"
            :query="query"
            :position="position"
            :paused="isPaused"
            :moving="isMoving"
            :selected-id="selectedId"
            :has-list="listState === null"
            :locked="isPreviewOpen"
            :queued="queue.length"
            :has-queue-shortcut="hasQueueShortcut"
            @section="showSection"
            @query="search"
            @position="setPosition"
            @name="startNaming({ section: $event, item: null })"
            @save-name="saveName"
            @drop-name="stopNaming"
            @move="moveSection"
            @remove="deleteSection"
            @paste-next="pasteNextQueued"
            @clear-queue="clearQueue"
            @assign-shortcut="openSettings('shortcuts')"
          />
          <ResizeGrip
            v-if="frame"
            :position="frame.position"
            :value="frame.size"
            :min="frame.min"
            :max="frame.max"
            :inert="isPreviewOpen"
            @resize="resize"
            @commit="commitSize"
          />
          <ListNotice
            v-if="listState"
            :state="listState"
            :orientation="orientation"
            :sections="sections"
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
            :queue="queuePlaces"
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
            :queued="selected ? (queuePlaces.get(selected.id) ?? null) : null"
            :section-name="sectionName"
            :inert="isPreviewOpen && !error"
            @press="run"
          />
          <SectionMenu
            v-if="isAssigning && selected"
            :anchor="cardOf(selected.id)"
            :sections="sections"
            :current="selected.section"
            @pick="pickSection"
            @create="nameForItem(selected.id)"
            @dismiss="dropAssigning"
            @lost="stopAssigning"
          />
        </div>
      </div>
      <PreviewPane
        v-if="isPreviewOpen && selected"
        ref="pane"
        class="shelf__pane"
        :item="selected"
        :content="previewContent"
        :picture="previewPicture"
        :revealed-text="revealed?.id === selected.id ? revealed.text : null"
        :status="statuses.get(selected.id) ?? null"
        :queued="queuePlaces.get(selected.id) ?? null"
        :place="place"
        :total="total"
        @press="run"
        @settings="openSettings('clipboard')"
        @shown="settlePicture('shown')"
        @failed="settlePicture('failed')"
      />
    </div>
    <div class="shelf__live" role="status">
      <span v-if="announcement" :key="announcement.id">{{ announcement.text }}</span>
    </div>
    <div class="shelf__live" role="status" aria-atomic="false">
      <span v-for="(part, index) in previewStatus" :key="index"
        >{{ index > 0 ? ' · ' : '' }}{{ part }}</span
      >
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
  display: flex;
  overflow: hidden;
}

.shelf--bottom {
  align-items: flex-end;
}

.shelf--right {
  justify-content: flex-end;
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
  inline-size: 100%;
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

.shelf--horizontal:not(.shelf--preview) .shelf__panel {
  max-block-size: var(--dock-size);
}

.shelf--vertical:not(.shelf--preview) .shelf__panel {
  max-inline-size: var(--dock-size);
}

.shelf--top .shelf__panel {
  flex-direction: column;
}

.shelf--bottom .shelf__panel {
  flex-direction: column-reverse;
}

.shelf--right .shelf__panel {
  flex-direction: row-reverse;
}

.shelf__dock {
  display: flex;
  flex: 1;
  min-inline-size: 0;
  min-block-size: 0;
  margin: -1px;
  container: shelf / inline-size;
}

.shelf--preview .shelf__dock {
  flex: none;
}

.shelf--preview.shelf--horizontal .shelf__dock {
  block-size: var(--dock-size);
}

.shelf--preview.shelf--vertical .shelf__dock {
  inline-size: var(--dock-size);
}

.shelf__body {
  position: relative;
  display: flex;
  flex: 1;
  flex-direction: column;
  min-inline-size: 0;
  margin: 1px;
}

.shelf--bottom .shelf__pane {
  box-shadow: inset 0 -1px var(--border-subtle);
}

.shelf--top .shelf__pane {
  box-shadow: inset 0 1px var(--border-subtle);
}

.shelf--left .shelf__pane {
  box-shadow: inset 1px 0 var(--border-subtle);
}

.shelf--right .shelf__pane {
  box-shadow: inset -1px 0 var(--border-subtle);
}

.shelf [inert] {
  visibility: hidden;
}

.shelf--horizontal .shelf__body {
  gap: 8px;
  padding-block: 10px 4px;
}

.shelf--horizontal .shelf__actions {
  margin-block-start: -4px;
}

.shelf--vertical .shelf__body {
  gap: 12px;
  padding: 16px;
}

.shelf--left .shelf__body {
  padding-inline-end: 20px;
}

.shelf--right .shelf__body {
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
