<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import type { Box } from '../../../annotation';
import Button from '../../../components/Button.vue';
import IconButton from '../../../components/IconButton.vue';
import type { FinishAction } from '../../../ipc/types';
import FloatingPanel from './FloatingPanel.vue';

defineProps<{ selection: Box; monitor: Box }>();

defineEmits<{ cancel: []; finish: [action: FinishAction] }>();

const { t } = useI18n();
</script>

<template>
  <FloatingPanel
    :selection="selection"
    :monitor="monitor"
    role="toolbar"
    :aria-label="t('tray.captureText')"
  >
    <IconButton icon="cancel" :label="t('overlay.cancel')" @click="$emit('cancel')" />
    <Button class="copy-text" variant="primary" @click="$emit('finish', 'ocr')">
      {{ t('action.ocrCopy') }}
    </Button>
  </FloatingPanel>
</template>

<style scoped>
.copy-text {
  margin-inline-start: 6px;
  font-size: 14px;
  font-weight: 700;
}
</style>
