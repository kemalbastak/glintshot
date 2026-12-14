<script setup lang="ts">
import { onBeforeUnmount, onMounted, shallowRef } from 'vue';
import { useI18n } from 'vue-i18n';
import type { SettingsTab } from '../../ipc/types';
import { useEvent } from '../../ipc/use-event';
import { useSettingsStore } from '../../stores/settings';
import AboutTab from './components/AboutTab.vue';
import ClipboardTab from './components/ClipboardTab.vue';
import EditorTab from './components/EditorTab.vue';
import GeneralTab from './components/GeneralTab.vue';
import SettingsNav, { SETTINGS_TABS } from './components/SettingsNav.vue';
import ShortcutsTab from './components/ShortcutsTab.vue';
import { useShortcutText } from './shortcut-text';

const views = {
  general: GeneralTab,
  shortcuts: ShortcutsTab,
  editor: EditorTab,
  clipboard: ClipboardTab,
  about: AboutTab,
};

const { t } = useI18n();
const { commandErrorText } = useShortcutText();
const store = useSettingsStore();

const tab = shallowRef<SettingsTab>(
  SETTINGS_TABS.find((name) => window.location.hash === `#${name}`) ?? 'general',
);

function show(next: SettingsTab): void {
  if (next === tab.value) return;
  store.error = null;
  store.patternError = false;
  tab.value = next;
}

const refreshPermission = (): void => void store.refreshPermission();

useEvent('settings', 'settings:changed', (view) => {
  store.view = view;
});
useEvent('settings', 'permission:changed', (permission) => {
  if (store.view) store.view = { ...store.view, permission };
});
useEvent('settings', 'settings:show-tab', (event) => show(event.tab));

onMounted(() => {
  void store.load();
  window.addEventListener('focus', refreshPermission);
});
onBeforeUnmount(() => window.removeEventListener('focus', refreshPermission));
</script>

<template>
  <div class="settings">
    <SettingsNav :tab="tab" @select="show" />
    <main :key="tab" class="settings__content">
      <h1 class="settings__title">{{ t('settings.title') }}</h1>
      <p
        v-if="store.error && (tab !== 'general' || !store.view)"
        class="settings__error"
        role="alert"
      >
        {{ commandErrorText(store.error) }}
      </p>
      <component :is="views[tab]" v-if="store.view" :view="store.view" />
    </main>
  </div>
</template>

<style scoped>
.settings {
  display: flex;
  block-size: 100vh;
  background: var(--surface-panel);
  color: var(--text-primary);
}

.settings__content {
  flex: 1;
  min-inline-size: 0;
  overflow-y: auto;
  padding-block: 24px;
  padding-inline: 32px;
}

.settings__title {
  position: absolute;
  inline-size: 1px;
  block-size: 1px;
  margin: 0;
  overflow: hidden;
  clip-path: inset(50%);
  white-space: nowrap;
}

.settings__error {
  margin-block: 0 12px;
  margin-inline: 0;
  color: var(--danger-text);
  font-size: 13px;
}
</style>
