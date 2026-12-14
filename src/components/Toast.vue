<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import Button from './Button.vue';
import Icon from './Icon.vue';
import IconButton from './IconButton.vue';
import type { ToastActionId, ToastKey, ToastView } from '../ipc/types';

const NOTICES: ReadonlySet<ToastKey> = new Set([
  'toast.saveFolderFallback',
  'toast.settingsReset',
  'toast.copiedPressPaste',
  'toast.pasteTruncated',
  'toast.historyReset',
  'toast.historyNewer',
]);

defineProps<{ toast: ToastView }>();

defineEmits<{ action: [toastId: number, action: ToastActionId]; dismiss: [toastId: number] }>();

const { t } = useI18n();
</script>

<template>
  <div class="toast" role="status">
    <Icon
      v-if="!NOTICES.has(toast.key)"
      class="toast__warning"
      data-test="toast-warning"
      name="warning"
      :size="18"
    />
    <p class="toast__message">{{ t(toast.key, toast.params) }}</p>
    <Button
      v-if="toast.action"
      data-test="toast-action"
      @click="$emit('action', toast.id, toast.action.id)"
    >
      {{ t(toast.action.labelKey) }}
    </Button>
    <IconButton :label="t('toast.dismiss')" icon="close" @click="$emit('dismiss', toast.id)" />
  </div>
</template>

<style scoped>
.toast {
  display: flex;
  align-items: center;
  gap: 8px;
  padding-block: 8px;
  padding-inline: 12px 4px;
  border: 1px solid var(--border-panel);
  border-radius: var(--r-12);
  background: var(--surface-panel);
  box-shadow: var(--shadow-card);
  color: var(--text-primary);
  font-size: 13px;
}

.toast__warning {
  color: var(--warning-text);
}

.toast__message {
  flex: 1;
  margin: 0;
  overflow-wrap: anywhere;
}
</style>
