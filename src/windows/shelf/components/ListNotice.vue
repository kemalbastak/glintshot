<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import Icon from '../../../components/Icon.vue';
import type { IconName } from '../../../components/icons';
import type { ShelfSectionView } from '../../../ipc/types';
import { formatShortcut } from '../../../i18n/shortcuts';
import { usePlatform } from '../../platform';
import type { Orientation } from '../keys';
import { buttonOf, nameOf, type EmptyState, type ListState, type StateButton } from '../list-state';

const props = defineProps<{
  state: ListState;
  orientation: Orientation;
  sections: readonly ShelfSectionView[];
}>();

defineEmits<{ press: [] }>();

const PLACEHOLDERS = 8;

const buttonKeys: Record<StateButton, string> = {
  retry: 'common.retry',
  clearSearch: 'shelf.clearSearch',
  openSettings: 'shelf.openSettings',
};
const emptyIcons: Record<EmptyState, IconName> = {
  all: 'clipboardHistory',
  off: 'clipboardHistory',
  pinned: 'pin',
  screenshots: 'image',
  screenshotsOff: 'image',
  links: 'link',
  code: 'text',
  section: 'clipboardHistory',
};

const { t } = useI18n();
const platform = usePlatform();

const button = computed(() => buttonOf(props.state));

const notice = computed<{ icon: IconName; title: string; help: string } | null>(() => {
  const { state } = props;
  switch (state.kind) {
    case 'failed':
      return { icon: 'warning', title: t('shelf.error.load'), help: '' };
    case 'noResults': {
      const help =
        state.section === 'all'
          ? t('shelf.noResultsAll')
          : t('shelf.noResultsSection', { section: nameOf(state.section, props.sections, t) });
      return { icon: 'clipboardHistory', title: t('shelf.noResults', { query: state.text }), help };
    }
    case 'empty': {
      const { why } = state;
      const icon = emptyIcons[why];
      if (why === 'screenshotsOff') {
        return { icon, title: t('shelf.empty.screenshots'), help: t('shelf.empty.screenshotsOff') };
      }
      const key = formatShortcut(['mod', why === 'section' ? 'S' : 'P'], platform);
      return { icon, title: t(`shelf.empty.${why}`), help: t(`shelf.empty.${why}Help`, { key }) };
    }
    default:
      return null;
  }
});
</script>

<template>
  <div
    v-if="state.kind === 'loading'"
    class="loading"
    :class="`loading--${orientation}`"
    aria-busy="true"
  >
    <span v-for="n in PLACEHOLDERS" :key="n" class="loading__item" aria-hidden="true" />
  </div>
  <div
    v-else
    class="notice"
    :class="`notice--${orientation}`"
    :role="state.kind === 'failed' ? 'alert' : undefined"
  >
    <template v-if="notice">
      <Icon class="notice__icon" :name="notice.icon" :size="24" />
      <p class="notice__title">{{ notice.title }}</p>
      <p v-if="notice.help" class="notice__help">{{ notice.help }}</p>
      <Button v-if="button" @click="$emit('press')">{{ t(buttonKeys[button]) }}</Button>
    </template>
  </div>
</template>

<style scoped>
.notice {
  display: flex;
  flex: 1;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-block-size: 0;
  overflow-y: auto;
  text-align: center;
}

.notice--horizontal {
  padding-inline: 16px;
}

.notice__icon {
  color: var(--text-muted);
}

.notice__title,
.notice__help {
  max-inline-size: 100%;
  margin: 0;
  overflow-wrap: anywhere;
}

.notice__title {
  font-size: 14px;
  font-weight: 600;
}

.notice__help {
  color: var(--text-secondary);
  font-size: 13px;
}

.loading {
  display: flex;
  flex: 1;
  gap: 12px;
  min-block-size: 0;
  overflow: hidden;
  padding-inline: 16px;
}

.loading__item {
  flex: none;
  block-size: 100%;
  max-block-size: 280px;
  aspect-ratio: 1;
  align-self: center;
  border-radius: var(--r-12);
  background: var(--surface-control);
}

.loading--vertical {
  flex-direction: column;
  gap: 8px;
  padding-inline: 0;
}

.loading--vertical .loading__item {
  inline-size: 100%;
  block-size: 80px;
  border-radius: var(--r-10);
  aspect-ratio: auto;
}
</style>
