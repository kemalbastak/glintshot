<script setup lang="ts">
import { onBeforeUnmount, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Icon from '../../../components/Icon.vue';
import IconButton from '../../../components/IconButton.vue';
import type { EditorNotice } from '../session';

const SHOWN_MS = 8_000;

const props = defineProps<{ notice: EditorNotice }>();

const emit = defineEmits<{ dismiss: [] }>();

const { t } = useI18n();
let timer: ReturnType<typeof setTimeout> | undefined;

function message(notice: EditorNotice): string {
  if (notice.kind === 'error') return t(notice.error.messageKey, { ...notice.error.params });
  return notice.kind === 'saved'
    ? t('editor.saved', { name: notice.fileName })
    : t('editor.copied');
}

watch(
  () => props.notice,
  () => {
    clearTimeout(timer);
    timer = setTimeout(() => emit('dismiss'), SHOWN_MS);
  },
  { immediate: true },
);

onBeforeUnmount(() => clearTimeout(timer));
</script>

<template>
  <div class="inline-toast" :class="{ 'inline-toast--error': notice.kind === 'error' }">
    <Icon :name="notice.kind === 'error' ? 'warning' : 'check'" :size="18" />
    <p class="message" :role="notice.kind === 'error' ? 'alert' : 'status'">
      {{ message(notice) }}
    </p>
    <IconButton icon="close" :label="t('toast.dismiss')" @click="$emit('dismiss')" />
  </div>
</template>

<style scoped>
.inline-toast {
  position: absolute;
  inset-block-start: 16px;
  inset-inline: 16px;
  display: flex;
  align-items: center;
  gap: 8px;
  inline-size: fit-content;
  max-inline-size: min(480px, calc(100% - 32px));
  margin-inline: auto;
  padding-block: 4px;
  padding-inline: 12px 4px;
  border: 1px solid var(--border-panel);
  border-radius: var(--r-12);
  background: var(--surface-panel);
  box-shadow: var(--shadow-toolbar);
  color: var(--text-primary);
  font-size: 13px;
}

.inline-toast--error {
  border-color: var(--danger-border);
  color: var(--danger-text);
}

.message {
  flex: 1;
  min-inline-size: 0;
  margin: 0;
  overflow-wrap: anywhere;
}
</style>
