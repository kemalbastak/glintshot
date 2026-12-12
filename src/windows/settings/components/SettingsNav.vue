<script setup lang="ts">
import { useI18n } from 'vue-i18n';

const { t } = useI18n();
</script>

<template>
  <nav class="nav" :aria-label="t('settings.nav')">
    <a class="nav__item" href="#general" aria-current="page" tabindex="0">
      {{ t('settings.general') }}
    </a>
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
  padding-inline: 12px;
  border-radius: var(--r-8);
  color: var(--text-secondary);
  font-size: 14px;
  text-decoration: none;
}

.nav__item[aria-current='page'] {
  background: var(--surface-control);
  color: var(--text-primary);
  font-weight: 600;
}
</style>
