<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, shallowRef, useTemplateRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Icon from '../../../components/Icon.vue';
import IconButton from '../../../components/IconButton.vue';
import type { ShelfPosition, ShelfSection, ShelfSectionView } from '../../../ipc/types';
import { keyOf, nameOf, tabsOf, userOf } from '../list-state';
import type { Naming } from '../use-sections';
import DockMenu from './DockMenu.vue';
import QueueChip from './QueueChip.vue';
import SectionNameField from './SectionNameField.vue';
import TabMenu from './TabMenu.vue';

const props = defineProps<{
  section: ShelfSection;
  sections: readonly ShelfSectionView[];
  naming: Naming | null;
  nameError: string | null;
  query: string;
  position: ShelfPosition;
  paused: boolean;
  moving: boolean;
  selectedId: number | null;
  hasList: boolean;
  locked: boolean;
  queued: number;
  hasQueueShortcut: boolean;
}>();

const emit = defineEmits<{
  section: [section: ShelfSection];
  query: [text: string];
  position: [position: ShelfPosition];
  name: [section: number | null];
  saveName: [name: string];
  dropName: [];
  move: [section: number, by: 1 | -1];
  remove: [section: number];
  pasteNext: [];
  clearQueue: [];
  assignShortcut: [];
}>();

const MAX_SEARCH_CHARS = 200;

const { t } = useI18n();
const field = useTemplateRef<HTMLInputElement>('field');
const tabs = useTemplateRef<HTMLElement>('tabs');
const plus = useTemplateRef('plus');
const menu = shallowRef<{ section: number; anchor: HTMLElement } | null>(null);
const hasMore = shallowRef({ before: false, after: false });

const tabList = computed(() =>
  tabsOf(props.sections).map((section) => ({
    section,
    key: keyOf(section),
    label: nameOf(section, props.sections, t),
    user: userOf(section),
  })),
);
const openKey = computed(() => keyOf(props.section));
const openUser = computed(() => userOf(props.section));
const menuPlace = computed(() => props.sections.findIndex(({ id }) => id === menu.value?.section));

const text = computed({ get: () => props.query, set: (typed) => emit('query', typed) });
const isSide = computed(() => props.position === 'left' || props.position === 'right');

const focusSearch = (): void => field.value?.focus();

function clear(): void {
  emit('query', '');
  focusSearch();
}

const show = (tab: Element | null | undefined): void =>
  tab?.scrollIntoView({ block: 'nearest', inline: 'nearest' });

function measure(): void {
  const box = tabs.value;
  if (!box) return;
  const before = box.scrollLeft > 0;
  const after = box.scrollLeft + box.clientWidth < box.scrollWidth - 1;
  if (before === hasMore.value.before && after === hasMore.value.after) return;
  hasMore.value = { before, after };
}

const buttonOfPlus = (): HTMLElement | null => plus.value?.$el ?? null;

function nameAnchor(): HTMLElement | null {
  const section = props.naming?.section ?? null;
  const tab = section === null ? null : tabs.value?.querySelector(`[data-user="${section}"]`);
  return tab instanceof HTMLElement ? tab : buttonOfPlus();
}

const nameBefore = (): string =>
  props.sections.find(({ id }) => id === props.naming?.section)?.name ?? '';

function dropName(): void {
  const anchor = nameAnchor();
  emit('dropName');
  anchor?.focus();
}

function press(section: ShelfSection): void {
  if (props.naming) emit('dropName');
  menu.value = null;
  emit('section', section);
}

function openMenu(section: number | null, anchor: EventTarget | null): void {
  if (section === null || !(anchor instanceof HTMLElement)) return;
  if (props.naming) emit('dropName');
  menu.value = menu.value?.anchor === anchor ? null : { section, anchor };
}

function closeMenu(): void {
  const anchor = menu.value?.anchor;
  menu.value = null;
  if (anchor?.isConnected) anchor.focus();
  else focusSearch();
}

function rename(section: number): void {
  menu.value = null;
  emit('name', section);
}

function move(section: number, by: 1 | -1): void {
  menu.value = null;
  focusSearch();
  emit('move', section, by);
}

function remove(section: number): void {
  menu.value = null;
  focusSearch();
  emit('remove', section);
}

const resized = new ResizeObserver(measure);
onMounted(() => {
  if (tabs.value) resized.observe(tabs.value);
  measure();
});
onBeforeUnmount(() => resized.disconnect());

watch(
  [openKey, () => props.sections],
  () => {
    show(tabs.value?.querySelector('[aria-selected="true"]'));
    measure();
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
      <div
        ref="tabs"
        class="header__tabs"
        :class="{
          'header__tabs--before': hasMore.before,
          'header__tabs--after': hasMore.after,
        }"
        role="tablist"
        :aria-label="t('shelf.sections')"
        @scroll.passive="measure"
      >
        <button
          v-for="one in tabList"
          :key="one.key"
          type="button"
          tabindex="0"
          class="header__tab"
          role="tab"
          :data-user="one.user ?? undefined"
          :title="one.label"
          :aria-selected="one.key === openKey"
          :aria-controls="hasList ? 'shelf-list' : undefined"
          @mousedown.prevent
          @click="press(one.section)"
          @focus="show($event.currentTarget as Element)"
          @contextmenu.prevent="openMenu(one.user, $event.currentTarget)"
        >
          <span class="header__tab-name">{{ one.label }}</span>
        </button>
      </div>
      <IconButton
        v-if="openUser !== null"
        data-region
        icon="more"
        :label="t('shelf.section.menu')"
        :title="t('shelf.section.menu')"
        aria-haspopup="menu"
        :aria-expanded="menu?.section === openUser"
        @mousedown.prevent
        @click="openMenu(openUser, $event.currentTarget)"
      />
      <IconButton
        ref="plus"
        data-region
        icon="plus"
        :label="t('shelf.section.new')"
        :title="t('shelf.section.new')"
        :aria-expanded="naming !== null && naming.section === null"
        @mousedown.prevent
        @click="naming ? dropName() : emit('name', null)"
      />
      <span v-if="paused" class="header__paused" :title="t('shelf.paused')">
        <Icon name="pause" :size="14" />
        <span class="header__paused-text">{{ t('shelf.paused') }}</span>
      </span>
    </div>
    <QueueChip
      v-if="queued > 0"
      :count="queued"
      :has-shortcut="hasQueueShortcut"
      @leave="focusSearch"
      @paste="emit('pasteNext')"
      @clear="emit('clearQueue')"
      @assign="emit('assignShortcut')"
    />
    <DockMenu
      class="header__dock"
      :position="position"
      :moving="moving"
      @change="emit('position', $event)"
      @leave="focusSearch"
    />
    <TabMenu
      v-if="menu && menuPlace >= 0"
      :key="menu.section"
      :anchor="menu.anchor"
      :name="sections[menuPlace]?.name ?? ''"
      :is-first="menuPlace === 0"
      :is-last="menuPlace === sections.length - 1"
      @rename="rename(menu.section)"
      @move="move(menu.section, $event)"
      @remove="remove(menu.section)"
      @dismiss="closeMenu"
      @lost="menu = null"
    />
    <SectionNameField
      v-if="naming"
      :key="naming.section ?? 'new'"
      :anchor="nameAnchor()"
      :name="nameBefore()"
      :error="nameError"
      @save="emit('saveName', $event)"
      @dismiss="dropName"
      @lost="emit('dropName')"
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
  min-inline-size: 120px;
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
  align-items: flex-start;
  gap: 4px;
  inline-size: 100%;
}

.header__tabs {
  display: flex;
  gap: 4px;
  min-inline-size: 0;
}

.header--wide .header__tabs {
  --fade-before: 0px;
  --fade-after: 0px;

  overflow-x: auto;
  mask-image: linear-gradient(
    to right,
    transparent,
    black var(--fade-before),
    black calc(100% - var(--fade-after)),
    transparent
  );
  scroll-padding-inline: 24px;
  scrollbar-width: none;
}

.header--wide .header__tabs--before {
  --fade-before: 24px;
}

.header--wide .header__tabs--after {
  --fade-after: 24px;
}

.header--wide .header__tabs::-webkit-scrollbar {
  display: none;
}

.header--side .header__tabs {
  flex: 1 1 calc(100% - 2 * (var(--hit-36) + 4px));
  flex-wrap: wrap;
  max-block-size: calc(3 * var(--hit-36) + 2 * 4px);
  overflow-y: auto;
}

.header--side .header__tabs::-webkit-scrollbar {
  inline-size: 6px;
}

.header--side .header__tabs::-webkit-scrollbar-thumb {
  border-radius: var(--r-pill);
  background: var(--border-strong);
}

.header__tab {
  flex: none;
  max-inline-size: min(160px, 100%);
  block-size: var(--hit-36);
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

.header__tab-name {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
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
