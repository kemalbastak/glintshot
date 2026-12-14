<script setup lang="ts">
import { computed, shallowRef } from 'vue';
import { useI18n } from 'vue-i18n';
import ModalDialog from '../../../components/ModalDialog.vue';
import Toggle from '../../../components/Toggle.vue';
import type { HistoryStateView } from '../../../ipc/types';

const props = defineProps<{ history: HistoryStateView; busy: boolean; failed: boolean }>();

const emit = defineEmits<{ confirm: [keepPinned: boolean]; cancel: [] }>();

const { t } = useI18n();
const wantsPinned = shallowRef(true);

const keepsPinned = computed(() => wantsPinned.value && props.history.pinned > 0);
const count = computed(() => props.history.total - (keepsPinned.value ? props.history.pinned : 0));
</script>

<template>
  <ModalDialog
    :title="t('settings.clipboard.clearTitle')"
    :body="history.total > 0 ? t('settings.clipboard.clearBody', { n: count }) : undefined"
    :confirm-label="busy ? t('settings.clipboard.clearing') : t('settings.clipboard.clearConfirm')"
    danger
    :busy="busy"
    :error="failed ? t('settings.clipboard.clearError') : undefined"
    @confirm="emit('confirm', keepsPinned)"
    @cancel="emit('cancel')"
  >
    <p v-if="history.oldCopy" class="clear__old">{{ t('settings.clipboard.clearOldCopy') }}</p>
    <Toggle
      v-if="history.pinned > 0"
      v-model="wantsPinned"
      class="clear__pinned"
      :label="t('settings.clipboard.keepPinned', { n: history.pinned })"
      :disabled="busy"
    />
  </ModalDialog>
</template>

<style scoped>
.clear__old {
  margin-block: 8px 0;
  margin-inline: 0;
  color: var(--text-secondary);
}

.clear__pinned {
  margin-block-start: 8px;
}
</style>
