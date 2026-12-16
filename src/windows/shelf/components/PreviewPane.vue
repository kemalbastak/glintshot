<script setup lang="ts">
import { computed, shallowRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Icon from '../../../components/Icon.vue';
import { formatShortcut } from '../../../i18n/shortcuts';
import { clipImageUrl, clipThumbUrl } from '../../../ipc/frame-url';
import type { ShelfFileStatus, ShelfItem, ShelfPreview } from '../../../ipc/types';
import { usePlatform } from '../../platform';
import { faceOf, kindKey } from '../card-facts';
import type { ShelfAction } from '../keys';
import { pictureShape } from '../preview-facts';
import type { PictureLoad } from '../use-preview';
import PreviewDetails from './PreviewDetails.vue';

const props = defineProps<{
  item: ShelfItem;
  content: ShelfPreview | null;
  picture: PictureLoad;
  revealedText: string | null;
  status: ShelfFileStatus | null;
  queued: number | null;
  place: number;
  total: number;
}>();

const emit = defineEmits<{
  press: [action: ShelfAction];
  settings: [];
  shown: [];
  failed: [];
}>();

const HIDDEN_VALUE = '••••';

const { t } = useI18n();
const platform = usePlatform();

const brokenThumb = shallowRef<number | null>(null);

const face = computed(() => faceOf(props.item));
const kind = computed(() => t(kindKey(props.item)));
const label = computed(() => [kind.value, props.item.app].filter(Boolean).join(', '));
const text = computed(() => props.content?.text ?? props.item.preview ?? '');
const maskedText = computed(
  () => props.revealedText ?? `${HIDDEN_VALUE} ${props.item.tail ?? ''}`.trim(),
);
const isLoading = computed(() => props.picture === 'waiting' || props.picture === 'loading');
const hasThumb = computed(() => props.picture !== 'shown' && brokenThumb.value !== props.item.id);

const pictureName = computed(() => {
  const { width: w, height: h } = props.item;
  return w === null || h === null
    ? kind.value
    : `${kind.value}, ${t('quickCard.dimensions', { w, h })}`;
});
const pictureSize = computed(() => {
  const { width, height } = props.item;
  if (!width || !height) return {};
  return { '--w': `${width}px`, '--h': `${height}px`, '--ratio': `${width} / ${height}` };
});

async function show({ currentTarget }: Event): Promise<void> {
  const image = currentTarget as HTMLImageElement;
  let isDecoded = true;
  try {
    await image.decode();
  } catch {
    isDecoded = false;
  }
  if (!image.isConnected) return;
  if (isDecoded) emit('shown');
  else emit('failed');
}

function fail({ currentTarget }: Event): void {
  if ((currentTarget as HTMLImageElement).isConnected) emit('failed');
}
</script>

<template>
  <div class="preview" role="region" :aria-label="label">
    <div class="preview__body">
      <div
        class="preview__content"
        :class="`preview__content--${face}`"
        role="group"
        tabindex="0"
        data-region
        :aria-label="kind"
      >
        <template v-if="face === 'image'">
          <div
            class="preview__picture"
            :class="`preview__picture--${pictureShape(item)}`"
            :style="pictureSize"
            :aria-busy="isLoading"
          >
            <img
              v-if="hasThumb"
              :key="`thumb-${item.id}`"
              class="preview__image"
              :src="clipThumbUrl(item.id)"
              :alt="pictureName"
              draggable="false"
              @error="brokenThumb = item.id"
            />
            <Icon v-else-if="picture !== 'shown'" class="preview__icon" name="image" :size="24" />
            <img
              v-if="picture === 'loading' || picture === 'shown'"
              v-show="picture === 'shown'"
              :key="`image-${item.id}`"
              class="preview__image"
              :src="clipImageUrl(item.id)"
              :alt="pictureName"
              draggable="false"
              @load="show"
              @error="fail"
            />
          </div>
          <p v-if="picture === 'failed'" class="preview__note preview__note--warning">
            <Icon name="warning" :size="14" />{{ t('shelf.preview.pictureFailed') }}
          </p>
        </template>
        <template v-else-if="face === 'masked'">
          <Icon class="preview__icon" name="lock" :size="18" />
          <p class="preview__text">{{ maskedText }}</p>
          <p class="preview__note">
            {{ t('shelf.reveal', { key: formatShortcut(['alt'], platform) }) }}
          </p>
        </template>
        <template v-else>
          <span v-if="face === 'color'" class="preview__swatch">
            <span class="preview__color" :style="{ backgroundColor: item.preview ?? '' }" />
          </span>
          <p v-if="item.title" class="preview__title">{{ item.title }}</p>
          <p class="preview__text">{{ text }}</p>
          <p v-if="content?.textCut" class="preview__note">{{ t('shelf.preview.textCut') }}</p>
        </template>
      </div>
      <PreviewDetails
        :item="item"
        :content="content"
        :status="status"
        :queued="queued"
        :place="place"
        :total="total"
        @press="emit('press', $event)"
        @settings="emit('settings')"
      />
    </div>
  </div>
</template>

<style scoped>
.preview {
  flex: 1;
  min-inline-size: 0;
  min-block-size: 0;
  overflow: hidden;
  animation: preview-in var(--motion-in) var(--motion-ease);
  container: preview / inline-size;
}

@keyframes preview-in {
  from {
    opacity: 0;
  }
}

.preview__body {
  display: flex;
  gap: 16px;
  block-size: 100%;
  padding: 16px;
}

.preview__content {
  flex: 1;
  min-inline-size: 0;
  min-block-size: 0;
  overflow: auto;
  border-radius: var(--r-8);
}

.preview__content:focus-visible {
  outline-offset: -2px;
}

.preview__picture {
  display: grid;
  grid-template: minmax(0, 1fr) / minmax(0, 1fr);
  place-items: center;
  inline-size: 100%;
  block-size: 100%;
  color: var(--text-muted);
}

.preview__image {
  grid-area: 1 / 1;
  inline-size: min(100%, var(--w, 100%));
  block-size: min(100%, var(--h, 100%));
  object-fit: contain;
}

.preview__picture--tall {
  grid-template-rows: auto;
  block-size: auto;
}

.preview__picture--tall .preview__image {
  block-size: auto;
  aspect-ratio: var(--ratio);
}

.preview__picture--wide {
  grid-template-columns: auto;
  inline-size: max-content;
  min-inline-size: 100%;
}

.preview__picture--wide .preview__image {
  inline-size: auto;
  aspect-ratio: var(--ratio);
}

.preview__icon {
  color: var(--text-muted);
}

.preview__text,
.preview__title,
.preview__note {
  margin: 0;
}

.preview__text {
  font-size: 14px;
  line-height: 1.5;
  overflow-wrap: anywhere;
  white-space: pre-wrap;
  -webkit-user-select: text;
  user-select: text;
}

.preview__content--code .preview__text {
  overflow-wrap: normal;
  white-space: pre;
}

.preview__content:is(.preview__content--code, .preview__content--color, .preview__content--masked)
  .preview__text {
  font-family: var(--font-mono);
  font-size: 13px;
}

.preview__title {
  margin-block-end: 8px;
  font-size: 16px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.preview__note {
  margin-block-start: 8px;
  color: var(--text-muted);
  font-size: 12px;
}

.preview__note--warning {
  display: flex;
  align-items: center;
  gap: 6px;
  color: var(--warning-text);
}

.preview__swatch {
  display: block;
  overflow: hidden;
  block-size: 50%;
  margin-block-end: 12px;
  border: 1px solid var(--swatch-ring);
  border-radius: var(--r-8);
  background: var(--surface-sunken);
}

.preview__color {
  display: block;
  block-size: 100%;
}

@container preview (inline-size < 720px) {
  .preview__body {
    flex-direction: column;
  }
}

@media (prefers-reduced-motion: reduce) {
  .preview {
    animation: none;
  }
}
</style>
