<script setup lang="ts">
import { computed, useTemplateRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Icon from '../../../components/Icon.vue';
import IconButton from '../../../components/IconButton.vue';
import type { ShelfPosition, ShelfSection } from '../../../ipc/types';
import { SECTIONS } from '../list-state';
import DockMenu from './DockMenu.vue';

const props = defineProps<{
  section: ShelfSection;
  query: string;
  position: ShelfPosition;
  paused: boolean;
  moving: boolean;
  selectedId: number | null;
  hasList: boolean;
  locked: boolean;
}>();

const emit = defineEmits<{
  section: [section: ShelfSection];
  query: [text: string];
  position: [position: ShelfPosition];
}>();

const MAX_SEARCH_CHARS = 200;

const { t } = useI18n();
const field = useTemplateRef<HTMLInputElement>('field');
const tabs = useTemplateRef<HTMLElement>('tabs');

const text = computed({ get: () => props.query, set: (typed) => emit('query', typed) });
const isSide = computed(() => props.position === 'left' || props.position === 'right');

const focusSearch = (): void => field.value?.focus();

function clear(): void {
  emit('query', '');
  focusSearch();
}

watch(
  () => props.section,
  () => {
    const selected = tabs.value?.querySelector('[aria-selected="true"]');
    selected?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  },
  { flush: 'post' },
);

defineExpose({ focusSearch, search: field });
</script>

<template>
  <div class="header" :class="isSide ? 'header--side' : 'header--wide'">
    <div class="header__search" data-region>
      <Icon class="header__icon" name="search" :size="16" />
      <input
        ref="field"
        v-model="text"
        class="header__field"
        type="text"
        role="combobox"
        aria-expanded="true"
        aria-autocomplete="list"
        :aria-controls="hasList ? 'shelf-list' : undefined"
        :aria-activedescendant="selectedId === null ? undefined : `shelf-item-${selectedId}`"
        :aria-label="t('shelf.search')"
        :placeholder="t(isSide ? 'shelf.searchHintShort' : 'shelf.searchHint')"
        :readonly="locked"
        :maxlength="MAX_SEARCH_CHARS"
        autocomplete="off"
        autocorrect="off"
        autocapitalize="off"
        spellcheck="false"
      />
      <IconButton
        v-if="query"
        class="header__clear"
        icon="close"
        :label="t('shelf.clearSearch')"
        @mousedown.prevent
        @click="clear"
      />
    </div>
    <div class="header__sections">
      <div ref="tabs" class="header__tabs" role="tablist" :aria-label="t('shelf.sections')">
        <button
          v-for="one in SECTIONS"
          :key="one"
          type="button"
          tabindex="0"
          class="header__tab"
          role="tab"
          :aria-selected="one === section"
          :aria-controls="hasList ? 'shelf-list' : undefined"
          @mousedown.prevent
          @click="emit('section', one)"
        >
          {{ t(`shelf.tab.${one}`) }}
        </button>
      </div>
      <span v-if="paused" class="header__paused" :title="t('shelf.paused')">
        <Icon name="pause" :size="14" />
        <span class="header__paused-text">{{ t('shelf.paused') }}</span>
      </span>
    </div>
    <DockMenu
      class="header__dock"
      :position="position"
      :moving="moving"
      @change="emit('position', $event)"
      @leave="focusSearch"
    />
  </div>
</template>

<style scoped>
.header {
  display: flex;
  flex: none;
  align-items: center;
  gap: 8px;
}

.header--wide {
  padding-inline: 16px;
}

.header--side {
  flex-wrap: wrap;
  row-gap: 12px;
}

.header__search {
  display: flex;
  align-items: center;
  min-inline-size: 160px;
  block-size: var(--hit-36);
  border: 1px solid var(--border-strong);
  border-radius: var(--r-10);
  background: var(--surface-control);
}

.header--wide .header__search {
  flex: 0 1 300px;
}

.header--side .header__search {
  flex: 1;
}

.header__search:has(.header__field:focus) {
  border-color: var(--color-accent);
  outline: 1px solid var(--color-accent);
}

.header__icon {
  margin-inline: 11px 8px;
  color: var(--text-muted);
}

.header__field {
  flex: 1;
  min-inline-size: 0;
  block-size: 100%;
  padding: 0;
  border: 0;
  background: transparent;
  font-size: 14px;
}

.header__field:focus {
  outline: none;
}

.header__field::placeholder {
  color: var(--text-muted);
}

.header__clear {
  margin-inline-end: -1px;
  color: var(--text-muted);
}

.header__clear:hover {
  color: var(--text-secondary);
}

.header__sections {
  display: flex;
  align-items: center;
  gap: 8px;
  min-inline-size: 0;
}

.header--wide .header__sections {
  flex: 1 1 0;
}

.header--side .header__sections {
  flex-wrap: wrap;
  order: 1;
  gap: 4px;
  inline-size: 100%;
}

.header__tabs {
  display: flex;
  gap: 4px;
  min-inline-size: 0;
}

.header--wide .header__tabs {
  overflow-x: auto;
  scrollbar-width: none;
}

.header--wide .header__tabs::-webkit-scrollbar {
  display: none;
}

.header--side .header__tabs {
  display: contents;
}

.header__tab {
  flex: none;
  max-inline-size: 100%;
  min-block-size: var(--hit-36);
  padding-block: 0;
  padding-inline: 14px;
  border: 0;
  border-radius: var(--r-8);
  background: transparent;
  color: var(--text-secondary);
  font-size: 13px;
  white-space: nowrap;
  cursor: pointer;
}

.header--side .header__tab {
  padding-inline: 10px;
  font-size: 12px;
}

.header__tab:hover,
.header__tab[aria-selected='true'] {
  background: var(--surface-selected);
}

.header__tab[aria-selected='true'] {
  color: var(--text-primary);
  font-weight: 600;
}

.header__tab:focus-visible {
  outline-offset: -2px;
}

.header__paused {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 6px;
  min-block-size: 24px;
  padding-inline: 10px;
  border-radius: var(--r-pill);
  background: var(--surface-control);
  color: var(--text-secondary);
  font-size: 12px;
  white-space: nowrap;
}

.header--wide .header__paused {
  margin-inline-start: auto;
}

@container shelf (inline-size < 1100px) {
  .header--wide .header__paused-text {
    position: absolute;
    inline-size: 1px;
    block-size: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
}
</style>
