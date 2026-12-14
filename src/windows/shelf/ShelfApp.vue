<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, useTemplateRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Icon from '../../components/Icon.vue';
import { usePlatform } from '../platform';
import ListNotice from './components/ListNotice.vue';
import ShelfList from './components/ShelfList.vue';
import { actionFor, type KeyContext } from './keys';
import { useShelf } from './use-shelf';

const MAX_SEARCH_CHARS = 200;
const COMPOSITION_KEY_CODE = 229;

const { t } = useI18n();
const platform = usePlatform();
const searchField = useTemplateRef<HTMLInputElement>('searchField');
const {
  isOpen,
  opening,
  frame,
  orientation,
  query,
  items,
  total,
  revision,
  selectedId,
  listState,
  revealed,
  statuses,
  isNumbered,
  now,
  error,
  announcement,
  select,
  search,
  pasteId,
  pressStateButton,
  showFiles,
  loadMore,
  run,
  release,
  dropNumbers,
} = useShelf();

const searchText = computed({ get: () => query.value, set: search });
const position = computed(() => frame.value?.position ?? 'bottom');

function focusOf(target: EventTarget | null): KeyContext['focus'] {
  if (target === searchField.value) return 'search';
  return target instanceof Element && target.closest('button') ? 'button' : 'other';
}

function keyDown(event: KeyboardEvent): void {
  if (!isOpen.value || event.keyCode === COMPOSITION_KEY_CODE) return;
  dropNumbers();
  const focus = focusOf(event.target);
  const action = actionFor(event, { platform, orientation: orientation.value, focus });
  if (!action) return;
  if (action.kind === 'type') {
    searchField.value?.focus();
    return;
  }
  event.preventDefault();
  run(action);
}

function keyUp({ key }: KeyboardEvent): void {
  if (key === 'Alt' || key === 'Meta' || key === 'Control') release();
}

watch(opening, () => searchField.value?.focus(), { flush: 'post' });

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
  >
    <input
      ref="searchField"
      v-model="searchText"
      class="shelf__search"
      type="text"
      role="combobox"
      aria-expanded="true"
      aria-autocomplete="list"
      :aria-controls="listState ? undefined : 'shelf-list'"
      :aria-activedescendant="selectedId === null ? undefined : `shelf-item-${selectedId}`"
      :aria-label="t('shelf.search')"
      :placeholder="t(orientation === 'vertical' ? 'shelf.searchHintShort' : 'shelf.searchHint')"
      :maxlength="MAX_SEARCH_CHARS"
      autocomplete="off"
      autocorrect="off"
      autocapitalize="off"
      spellcheck="false"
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
    <p v-if="error" class="shelf__error" role="alert">
      <Icon name="warning" :size="14" />{{ error }}
    </p>
    <div class="shelf__live" role="status">
      <template v-if="announcement">{{ announcement.text }}</template>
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
  position: fixed;
  inset: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  border: 1px solid var(--border-panel);
  border-radius: var(--r-16);
  background: var(--surface-panel);
}

.shelf--horizontal {
  gap: 8px;
  padding-block: 10px 4px;
}

.shelf--vertical {
  gap: 12px;
  padding: 16px;
}

.shelf--left {
  padding-inline-end: 20px;
}

.shelf--right {
  padding-inline-start: 20px;
}

.shelf__search {
  flex: none;
  block-size: var(--hit-36);
  padding-inline: 12px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-10);
  background: var(--surface-control);
  color: var(--text-primary);
  font-size: 14px;
}

.shelf--horizontal .shelf__search {
  inline-size: 300px;
  margin-inline: 16px;
}

.shelf__search::placeholder {
  color: var(--text-muted);
}

.shelf__search:focus {
  border-color: var(--color-accent);
  outline: 1px solid var(--color-accent);
  outline-offset: 0;
}

.shelf__error {
  position: absolute;
  inset-block-end: 0;
  inset-inline: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  min-block-size: var(--hit-36);
  margin: 0;
  padding-inline: 16px;
  background: var(--surface-panel);
  color: var(--danger-text);
  font-size: 12px;
}

.shelf__live {
  position: absolute;
  inline-size: 1px;
  block-size: 1px;
  overflow: hidden;
  clip-path: inset(50%);
  white-space: nowrap;
}
</style>
