<script setup lang="ts">
import { onBeforeUnmount, onMounted } from 'vue';
import { useI18n } from 'vue-i18n';
import { useEvent } from '../../ipc/use-event';
import { useSettingsStore } from '../../stores/settings';
import GeneralTab from './components/GeneralTab.vue';
import SettingsNav from './components/SettingsNav.vue';

const { t } = useI18n();
const store = useSettingsStore();

const refreshPermission = (): void => void store.refreshPermission();

useEvent('settings', 'settings:changed', (view) => {
  store.view = view;
});
useEvent('settings', 'permission:changed', (permission) => {
  if (store.view) store.view = { ...store.view, permission };
});

onMounted(() => {
  void store.load();
  window.addEventListener('focus', refreshPermission);
});
onBeforeUnmount(() => window.removeEventListener('focus', refreshPermission));
</script>

<template>
  <div class="settings">
    <SettingsNav />
    <main class="settings__content">
      <h1 class="settings__title">{{ t('settings.title') }}</h1>
      <GeneralTab v-if="store.view" :view="store.view" />
      <p v-else-if="store.error" class="settings__error" role="alert">
        {{ t(store.error.messageKey, store.error.params) }}
      </p>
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
  margin: 0;
  color: var(--danger-text);
}
</style>
