<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { formatShortcut } from '../../../i18n/shortcuts';
import type { ShelfFileStatus, ShelfItem, ShelfPreview } from '../../../ipc/types';
import { usePlatform } from '../../platform';
import { fileEnding, fileSize, kindKey } from '../card-facts';
import type { ShelfAction } from '../keys';
import { isPicture, pictureNote } from '../preview-facts';
import ShelfActions from './ShelfActions.vue';

const props = defineProps<{
  item: ShelfItem;
  content: ShelfPreview | null;
  status: ShelfFileStatus | null;
  queued: number | null;
  place: number;
  total: number;
}>();

const emit = defineEmits<{ press: [action: ShelfAction]; settings: [] }>();

const { t, locale } = useI18n();
const platform = usePlatform();

const savedAt = computed(() => {
  const at = props.content?.createdAt;
  if (at === undefined) return '';
  const format = { dateStyle: 'medium', timeStyle: 'short' } as const;
  return new Intl.DateTimeFormat(locale.value, format).format(at);
});

const size = computed(() => {
  const { item, status } = props;
  if (status?.missing) return t('shelf.missing');
  const bytes = item.kind === 'file' ? (status?.bytes ?? null) : item.bytes;
  if (item.kind === 'file' || isPicture(item)) {
    return bytes === null ? '' : fileSize(bytes, locale.value);
  }
  return item.chars === null ? '' : t('shelf.characters', item.chars);
});

const dimensions = computed(() => {
  const { width: w, height: h, reduced } = props.item;
  if (w === null || h === null) return '';
  return reduced ? t('shelf.reduced', { w, h }) : t('quickCard.dimensions', { w, h });
});

const format = computed(() => {
  const { item } = props;
  if (isPicture(item)) return t('format.png');
  return item.kind === 'file' && item.fileCount === 1 ? (fileEnding(item.preview ?? '') ?? '') : '';
});

const whereabouts = computed(() => {
  const { place, total, queued } = props;
  const position = t('shelf.preview.position', { n: place, total });
  return queued === null ? position : `${position} · ${t('shelf.queue.place', { n: queued })}`;
});

const facts = computed(() => {
  const { item } = props;
  const known = [
    { name: t('shelf.preview.kind'), value: t(kindKey(item)) },
    { name: t('shelf.preview.app'), value: item.app ?? '' },
    { name: t('shelf.preview.size'), value: size.value },
    { name: t('shelf.preview.dimensions'), value: dimensions.value },
    { name: t('shelf.preview.format'), value: format.value },
  ].filter(({ value }) => value !== '');
  return [...known, { name: t('shelf.preview.saved'), value: savedAt.value }];
});

const picture = computed(() => props.content?.picture ?? null);
const note = computed(() => pictureNote(props.content));
</script>

<template>
  <div class="details">
    <p class="details__place">{{ whereabouts }}</p>
    <dl class="details__facts">
      <template v-for="{ name, value } in facts" :key="name">
        <dt class="details__name">{{ name }}</dt>
        <dd class="details__value">{{ value }}</dd>
      </template>
    </dl>
    <ShelfActions
      class="details__actions"
      :item="item"
      :error="null"
      orientation="vertical"
      :overlay="false"
      :queued="queued"
      preview
      @press="emit('press', $event)"
    />
    <section
      v-if="picture"
      class="details__picture"
      data-region
      :aria-label="t('shelf.preview.pictureText')"
    >
      <div class="details__head">
        <h2 class="details__title">{{ t('shelf.preview.pictureText') }}</h2>
        <button
          v-if="picture.state === 'done'"
          type="button"
          tabindex="0"
          class="details__button"
          @mousedown.prevent
          @click="emit('press', { kind: 'copyText' })"
        >
          <span aria-hidden="true" class="details__key">{{
            formatShortcut(['mod', 'C'], platform)
          }}</span>
          {{ t('action.ocrCopy') }}
        </button>
      </div>
      <button
        v-if="picture.state === 'off'"
        type="button"
        role="link"
        tabindex="0"
        class="details__button details__button--link"
        @mousedown.prevent
        @click="emit('settings')"
      >
        {{ t('shelf.preview.off') }}
      </button>
      <p v-else-if="note" class="details__note">{{ t(note) }}</p>
      <p v-else class="details__text">{{ picture.text }}</p>
    </section>
  </div>
</template>

<style scoped>
.details {
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 12px;
  inline-size: 280px;
  overflow-y: auto;
  font-size: 13px;
}

.details__place {
  margin: 0;
  color: var(--text-muted);
  font-size: 12px;
}

.details__facts {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  gap: 4px 12px;
  margin: 0;
}

.details__name {
  color: var(--text-muted);
}

.details__value {
  min-block-size: 1.4em;
  margin: 0;
  overflow-wrap: anywhere;
}

.details .details__actions {
  margin-inline: 0;
}

.details__picture {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.details__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-block-size: var(--hit-36);
}

.details__title {
  margin: 0;
  font-size: 13px;
  font-weight: 600;
}

.details__button {
  min-block-size: var(--hit-36);
  padding-block: 0;
  padding-inline: 8px;
  border: 0;
  border-radius: var(--r-8);
  background: transparent;
  color: var(--text-secondary);
  font-size: 12px;
  cursor: pointer;
}

.details__button:hover {
  background: var(--surface-selected);
}

.details__button:focus-visible {
  outline-offset: -2px;
}

.details__button--link {
  align-self: flex-start;
  padding-inline: 0;
  color: var(--link);
  text-decoration: underline;
}

.details__key {
  color: var(--text-primary);
  font-weight: 600;
}

.details__note,
.details__text {
  margin: 0;
}

.details__note {
  color: var(--text-muted);
}

.details__text {
  overflow-wrap: anywhere;
  white-space: pre-wrap;
  -webkit-user-select: text;
  user-select: text;
}

@container preview (inline-size < 720px) {
  .details {
    inline-size: auto;
    max-block-size: 50%;
  }
}
</style>
