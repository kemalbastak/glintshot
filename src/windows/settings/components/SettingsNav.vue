<script lang="ts">
import type { SettingsTab } from '../../../ipc/types';

export const SETTINGS_TABS: readonly SettingsTab[] = [
  'general',
  'shortcuts',
  'editor',
  'clipboard',
  'about',
];
</script>

<script setup lang="ts">
import { useI18n } from 'vue-i18n';

defineProps<{ tab: SettingsTab }>();

defineEmits<{ select: [tab: SettingsTab] }>();

const LABELS = {
  general: 'settings.general',
  shortcuts: 'settings.shortcuts',
  editor: 'settings.editor',
  clipboard: 'settings.clipboard',
  about: 'settings.nav.about',
} as const satisfies Record<SettingsTab, string>;

const { t } = useI18n();
</script>

<template>
  <nav class="nav" :aria-label="t('settings.nav')">
    <button
      v-for="name in SETTINGS_TABS"
      :key="name"
      type="button"
      tabindex="0"
      class="nav__item"
      :aria-current="name === tab ? 'page' : undefined"
      @click="$emit('select', name)"
    >
      {{ t(LABELS[name]) }}
    </button>
  </nav>
</template>

<style scoped>
.nav {
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 2px;
  inline-size: 200px;
  padding-block: 16px;
  padding-inline: 10px;
  background: var(--surface-chrome);
}

.nav__item {
  display: flex;
  align-items: center;
  min-block-size: var(--hit-40);
  padding-block: 0;
  padding-inline: 12px;
  border: 0;
  border-radius: var(--r-8);
  background: transparent;
  color: var(--text-secondary);
  font-size: 14px;
  text-align: start;
  overflow-wrap: anywhere;
  cursor: pointer;
}

.nav__item[aria-current='page'] {
  background: var(--surface-control);
  color: var(--text-primary);
  font-weight: 600;
}
</style>
