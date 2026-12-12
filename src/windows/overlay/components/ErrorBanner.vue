<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import type { GlintError } from '../../../ipc/errors';

defineProps<{ error: GlintError }>();

const { t } = useI18n();
</script>

<template>
  <div class="error-banner" role="alert">{{ t(error.messageKey, { ...error.params }) }}</div>
</template>

<style scoped>
.error-banner {
  position: absolute;
  inset-block-start: 48px;
  inset-inline-start: 50%;
  max-inline-size: 480px;
  padding-block: 10px;
  padding-inline: 16px;
  border: 1px solid var(--danger-border);
  border-radius: var(--r-12);
  background: var(--surface-panel);
  box-shadow: var(--shadow-toolbar);
  color: var(--danger-text);
  font-size: 13px;
  pointer-events: none;
  transform: translateX(-50%);
}
</style>
