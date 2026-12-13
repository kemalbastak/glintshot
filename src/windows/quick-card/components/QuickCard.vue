<script setup lang="ts">
import { computed, watch, type ObjectDirective } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import Icon from '../../../components/Icon.vue';
import type { GlintError } from '../../../ipc/errors';
import { shotUrl } from '../../../ipc/frame-url';
import type { QuickCardView } from '../../../ipc/types';
import { usePressDrag, type PressPoint } from '../use-press-drag';
import type { CardAction } from '../use-quick-card';

const props = defineProps<{ card: QuickCardView; error: GlintError | null }>();

const emit = defineEmits<{ action: [action: CardAction]; drag: [at: PressPoint] }>();

const { t } = useI18n();

const { press, release } = usePressDrag((at) => emit('drag', at));
watch(() => props.card.shotId, release);

const vReleaseImage: ObjectDirective<HTMLImageElement> = {
  unmounted: (image) => image.removeAttribute('src'),
};

const statusText = computed(() => {
  const { status } = props.card;
  if (status.kind === 'plain') return '';
  return status.kind === 'copied'
    ? t('quickCard.copied')
    : t('quickCard.saved', { name: status.fileName });
});
</script>

<template>
  <section class="card" data-test="card">
    <div class="card__preview">
      <img
        :key="card.shotId"
        v-release-image
        class="card__image"
        :src="shotUrl(card.shotId, true)"
        alt=""
        draggable="false"
        @pointerdown="press"
      />
      <button
        type="button"
        class="card__close"
        :aria-label="t('common.close')"
        @click="$emit('action', 'close')"
      >
        <span class="card__close-disc"><Icon name="close" :size="14" /></span>
      </button>
    </div>
    <div class="card__info">
      <Icon v-if="statusText" class="card__check" name="check" :size="16" />
      <span
        class="card__status"
        role="status"
        data-test="status"
        :title="statusText || undefined"
        >{{ statusText }}</span
      >
      <span class="card__dimensions" data-test="dimensions">{{
        t('quickCard.dimensions', { w: card.width, h: card.height })
      }}</span>
    </div>
    <p v-if="error" class="card__error" role="alert">
      {{ t(error.messageKey, { ...error.params }) }}
    </p>
    <div class="card__actions">
      <Button class="card__action" variant="primary" size="lg" @click="$emit('action', 'edit')">
        {{ t('quickCard.edit') }}
      </Button>
      <Button class="card__action" size="lg" @click="$emit('action', 'save')">
        {{ t('action.save') }}
      </Button>
      <Button class="card__action" size="lg" @click="$emit('action', 'copy')">
        {{ t('action.copy') }}
      </Button>
      <Button class="card__action" size="lg" @click="$emit('action', 'pin')">
        {{ t('action.pin') }}
      </Button>
    </div>
  </section>
</template>

<style scoped>
.card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 12px;
  border: 1px solid var(--border-panel);
  border-radius: var(--r-14);
  background: var(--surface-panel);
  color: var(--text-primary);
  font-size: 13px;
}

.card__preview {
  position: relative;
  block-size: 170px;
  overflow: hidden;
  border-radius: var(--r-8);
  background: var(--surface-sunken);
}

.card__image {
  display: block;
  inline-size: 100%;
  block-size: 100%;
  object-fit: contain;
}

.card__close {
  position: absolute;
  inset-block-start: 4px;
  inset-inline-end: 4px;
  display: grid;
  place-items: center;
  inline-size: var(--hit-36);
  block-size: var(--hit-36);
  padding: 0;
  border: 0;
  border-radius: 50%;
  background: transparent;
  color: var(--text-primary);
  cursor: pointer;
}

.card__close-disc {
  display: grid;
  place-items: center;
  inline-size: 28px;
  block-size: 28px;
  border-radius: 50%;
  background: var(--close-bg);
}

.card__close:hover .card__close-disc {
  background: var(--surface-selected);
}

.card__info {
  display: flex;
  align-items: center;
  gap: 8px;
}

.card__check {
  color: var(--success);
}

.card__status {
  min-inline-size: 0;
  overflow: hidden;
  color: var(--text-secondary-alt);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.card__dimensions {
  flex: none;
  margin-inline-start: auto;
  color: var(--text-muted);
  font-variant-numeric: tabular-nums;
}

.card__error {
  margin: 0;
  color: var(--danger-text);
}

.card__actions {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
}

.card__actions .card__action {
  padding-inline: 4px;
  font-weight: 600;
}
</style>
