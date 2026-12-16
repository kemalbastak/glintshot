<script setup lang="ts">
import { computed, shallowRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Icon from '../../../components/Icon.vue';
import { formatShortcut } from '../../../i18n/shortcuts';
import { clipThumbUrl } from '../../../ipc/frame-url';
import type { ShelfFileStatus, ShelfItem } from '../../../ipc/types';
import { usePlatform } from '../../platform';
import {
  age,
  faceOf,
  fileEnding,
  fileSize,
  hostOf,
  kindKey,
  shortText,
  titleLines,
  wholeLines,
  type CardLayout,
} from '../card-facts';

const props = defineProps<{
  item: ShelfItem;
  layout: CardLayout;
  side: number;
  selected: boolean;
  revealedText: string | null;
  index: number | null;
  queued: number | null;
  status: ShelfFileStatus | null;
  now: number;
  place: number;
  total: number;
}>();

const HIDDEN_VALUE = '••••';

const { t, locale } = useI18n();
const platform = usePlatform();

const thumbFailed = shallowRef(false);

const face = computed(() => faceOf(props.item));
const isText = computed(() => face.value === 'text' || face.value === 'code');
const isRow = computed(() => props.layout === 'row');
const isMissing = computed(() => props.status?.missing === true);
const kind = computed(() => t(kindKey(props.item)));
const preview = computed(() => props.item.preview ?? '');
const ending = computed(() => fileEnding(preview.value));
const moreFiles = computed(() => (props.item.fileCount ?? 1) - 1);

const time = computed(() => {
  const { key, n } = age(props.item.usedAt, props.now);
  return t(key, n);
});

const imageSize = computed(() => {
  const { width: w, height: h, reduced } = props.item;
  if (w === null || h === null) return '';
  return reduced ? t('shelf.reduced', { w, h }) : t('quickCard.dimensions', { w, h });
});

const title = computed(() => {
  switch (face.value) {
    case 'masked':
      return props.revealedText ?? `${HIDDEN_VALUE} ${props.item.tail ?? ''}`;
    case 'link':
      return props.item.title ?? hostOf(preview.value);
    case 'image':
      return isRow.value ? kind.value : '';
    default:
      return preview.value;
  }
});

const fileDetail = computed(() => {
  if (moreFiles.value > 0) return t('shelf.moreFiles', { n: moreFiles.value });
  const bytes = props.status?.bytes ?? null;
  return bytes === null ? '' : fileSize(bytes, locale.value);
});

const detail = computed(() => {
  switch (face.value) {
    case 'masked':
      return isRow.value
        ? t('shelf.kindHidden', { kind: kind.value })
        : t('shelf.reveal', { key: formatShortcut(['alt'], platform) });
    case 'link':
      return preview.value;
    case 'image':
      return imageSize.value;
    case 'color':
      return isRow.value ? kind.value : '';
    case 'file':
      return fileDetail.value;
    default:
      return t('shelf.characters', props.item.chars ?? 0);
  }
});

const name = computed(() => {
  const { item } = props;
  const pinned = item.pinned ? [t('shelf.pinned')] : [];
  const queued = props.queued === null ? [] : [t('shelf.queue.place', { n: props.queued })];
  if (face.value === 'masked') {
    const masked = t('shelf.maskedName', { kind: kind.value, tail: item.tail ?? '' });
    return [masked, ...pinned, ...queued].join(', ');
  }
  const text = face.value === 'image' ? imageSize.value : shortText(item.title ?? preview.value);
  const marks = [
    ...pinned,
    ...(isMissing.value ? [t('shelf.missing')] : []),
    ...(item.truncated ? [t('shelf.truncated')] : []),
    ...queued,
  ];
  const parts = [kind.value, text, item.app ?? '', time.value, ...marks];
  return parts.filter((part) => part !== '').join(', ');
});
</script>

<template>
  <div
    :id="`shelf-item-${item.id}`"
    class="card"
    :class="[`card--${layout}`, `card--${face}`, { 'card--selected': selected }]"
    role="option"
    :aria-label="name"
    :aria-selected="selected"
    :aria-posinset="place"
    :aria-setsize="total"
  >
    <span v-if="face === 'image'" class="card__thumb">
      <Icon v-if="thumbFailed" name="image" />
      <img
        v-else
        class="card__image"
        :src="clipThumbUrl(item.id)"
        alt=""
        draggable="false"
        @error="thumbFailed = true"
      />
    </span>
    <span
      v-else-if="face === 'file'"
      class="card__badge"
      :class="{ 'card__badge--missing': isMissing }"
      data-test="badge"
    >
      <template v-if="ending">{{ ending }}</template>
      <Icon v-else name="file" :size="18" />
    </span>
    <span v-else-if="face === 'color'" class="card__swatch">
      <span class="card__color" :style="{ backgroundColor: preview }" />
    </span>
    <span v-else-if="face === 'link'" class="card__tile card__tile--link">
      <Icon name="link" :size="18" />
    </span>
    <span v-else-if="face === 'masked'" class="card__lock" :class="{ card__tile: isRow }">
      <Icon name="lock" :size="16" />
      <span v-if="!isRow">{{ t('shelf.sensitiveHidden') }}</span>
    </span>

    <div class="card__head">
      <span v-if="isText || !isRow" class="card__kind">{{ kind }}</span>
      <span v-else class="card__title">{{ title }}</span>
      <Icon v-if="item.kind === 'screenshot'" class="card__mark" name="logo" :size="12" />
      <Icon v-if="item.pinned" class="card__mark" name="pin" :size="12" />
      <span
        v-if="queued !== null"
        class="card__queued"
        data-test="queued"
        :title="t('shelf.queue.place', { n: queued })"
        >{{ queued }}</span
      >
      <span v-if="isText && isRow && item.truncated" class="card__cut">
        {{ t('shelf.truncated') }}
      </span>
      <kbd v-if="index !== null" class="card__key">{{ index }}</kbd>
      <template v-else>
        <span class="card__app">{{ item.app }}</span>
        <span class="card__time"><span v-if="item.app" class="card__dot">· </span>{{ time }}</span>
      </template>
    </div>

    <div v-if="isText" class="card__text">
      <p class="card__lines" :style="{ '--lines': wholeLines(face, layout, side) }">
        {{ preview }}
      </p>
    </div>
    <span
      v-else-if="!isRow && title"
      class="card__title"
      :style="{ '--lines': titleLines(side) }"
      >{{ title }}</span
    >

    <span v-if="isMissing" class="card__detail card__warning">
      <Icon name="warning" :size="12" />{{ t('shelf.missing') }}
    </span>
    <span v-else-if="isText && item.truncated && !isRow" class="card__detail card__warning">
      {{ t('shelf.truncated') }}
    </span>
    <span v-else-if="detail && !(isText && isRow)" class="card__detail">{{ detail }}</span>
  </div>
</template>

<style scoped>
.card {
  --pad-block: 12px;
  --pad-inline: 12px;
  --edge: 1px;

  display: flex;
  flex-direction: column;
  gap: 8px;
  overflow: hidden;
  padding-block: calc(var(--pad-block) + 1px - var(--edge));
  padding-inline: calc(var(--pad-inline) + 1px - var(--edge));
  border: var(--edge) solid var(--border-strong);
  border-radius: var(--r-12);
  background: var(--surface-control);
  color: var(--text-primary);
  cursor: default;
}

.card:hover {
  background: var(--surface-selected);
}

.card--selected {
  --edge: 2px;

  border-color: var(--color-accent);
}

.card__head {
  display: flex;
  order: -1;
  flex: none;
  align-items: center;
  gap: 6px;
  min-inline-size: 0;
  font-size: 11px;
  white-space: nowrap;
}

.card__kind {
  overflow: hidden;
  text-overflow: ellipsis;
  color: var(--text-secondary-alt);
  font-weight: 600;
}

.card__mark {
  color: var(--color-accent);
}

.card__queued {
  flex: none;
  box-sizing: border-box;
  min-inline-size: 16px;
  padding-inline: 4px;
  border-radius: var(--r-pill);
  background: var(--color-accent);
  color: var(--color-on-accent);
  font-weight: 700;
  line-height: 16px;
  text-align: center;
}

.card__cut {
  overflow: hidden;
  color: var(--warning-text);
  text-overflow: ellipsis;
}

.card__app,
.card__time {
  color: var(--text-muted);
}

.card__app {
  flex: 0 1000 auto;
  min-inline-size: 0;
  margin-inline-start: auto;
  overflow: hidden;
  text-overflow: ellipsis;
}

.card__time {
  flex: none;
  margin-inline-start: -2px;
}

.card:hover :is(.card__app, .card__time, .card__detail, .card__lock) {
  color: var(--text-secondary);
}

.card__key {
  flex: none;
  min-inline-size: 16px;
  margin-inline-start: auto;
  border-radius: var(--r-4);
  background: var(--surface-sunken);
  text-align: center;
}

.card__text {
  flex: 1;
  min-block-size: 0;
}

.card__lines {
  display: -webkit-box;
  overflow: hidden;
  margin: 0;
  font-size: 14px;
  line-height: 1.45;
  overflow-wrap: anywhere;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: var(--lines);
}

.card--code .card__text {
  padding: 10px;
  border-radius: var(--r-6);
  background: var(--surface-sunken);
}

.card--code .card__lines {
  display: block;
  max-block-size: calc(var(--lines) * 1.45em);
  color: var(--text-secondary-alt);
  font-family: var(--font-mono);
  font-size: 12px;
  overflow-wrap: normal;
  white-space: pre;
}

.card__title {
  display: -webkit-box;
  flex: none;
  overflow: hidden;
  font-size: 14px;
  font-weight: 600;
  overflow-wrap: anywhere;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: var(--lines);
}

.card--masked .card__title,
.card--color .card__title {
  font-family: var(--font-mono);
  font-size: 13px;
  font-weight: 400;
}

.card--masked .card__title {
  flex: 0 1 auto;
  min-block-size: 0;
  -webkit-line-clamp: none;
}

.card__detail {
  flex: none;
  overflow: hidden;
  color: var(--text-muted);
  font-size: 12px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.card--card:is(.card--text, .card--code, .card--image, .card--masked) .card__detail {
  margin-block-start: auto;
  font-size: 11px;
}

.card--link .card__detail,
.card--link:hover .card__detail {
  color: var(--link);
}

.card .card__warning {
  display: flex;
  align-items: center;
  gap: 4px;
  color: var(--warning-text);
}

.card__tile,
.card__badge,
.card__swatch,
.card__thumb {
  display: grid;
  flex: none;
  place-items: center;
  overflow: hidden;
}

.card__tile,
.card--row :is(.card__badge, .card__swatch) {
  inline-size: 36px;
  block-size: 36px;
}

.card__tile {
  border-radius: var(--r-8);
  background: var(--surface-selected);
}

.card__tile--link {
  color: var(--link);
}

.card__lock {
  flex: none;
  color: var(--text-muted);
  font-size: 12px;
}

.card--card .card__lock {
  display: flex;
  align-items: center;
  gap: 8px;
}

.card__badge {
  inline-size: 44px;
  block-size: 54px;
  border-radius: var(--r-6);
  background: var(--surface-selected);
  color: var(--text-secondary-alt);
  font-size: 10px;
  font-weight: 700;
}

.card__badge--missing,
.card--file:has(.card__badge--missing) .card__title {
  color: var(--text-muted);
}

.card__swatch {
  border: 1px solid var(--swatch-ring);
  border-radius: var(--r-8);
  background: var(--surface-sunken);
}

.card__color {
  inline-size: 100%;
  block-size: 100%;
}

.card__thumb {
  border-radius: var(--r-6);
  background: var(--surface-sunken);
  color: var(--text-muted);
}

.card__image {
  inline-size: 100%;
  block-size: 100%;
  object-fit: contain;
}

.card--card :is(.card__swatch, .card__thumb) {
  flex: 1;
  min-block-size: 0;
}

.card--row {
  --pad-block: 10px;

  gap: 4px;
  border-radius: var(--r-10);
}

.card--row .card__lines {
  font-size: 13px;
}

.card--row.card--code .card__text {
  padding: 0;
  background: transparent;
}

.card--row.card--code .card__lines {
  font-size: 12px;
}

.card--row:not(.card--text, .card--code) {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  gap: 2px 12px;
  align-content: center;
}

.card--row.card--image {
  --pad-block: 9px;
}

.card--row .card__thumb {
  inline-size: 96px;
  block-size: 60px;
}

.card--row:not(.card--text, .card--code) > :first-child {
  grid-row: span 2;
}

.card--row:not(.card--text, .card--code) .card__head {
  order: 0;
  align-self: end;
}

.card--row:not(.card--text, .card--code) .card__head:nth-last-child(1) {
  grid-row: span 2;
  align-self: center;
}

.card--row .card__title {
  display: block;
  flex: 0 1 auto;
  min-inline-size: 0;
  font-size: 13px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

@container shelf (inline-size < 380px) {
  .card--row :is(.card__app, .card__dot) {
    display: none;
  }

  .card--row .card__time {
    margin-inline-start: auto;
  }

  .card--row .card__thumb {
    inline-size: 72px;
  }
}
</style>
