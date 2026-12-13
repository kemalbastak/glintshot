<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import type { Box } from '../../../annotation';
import Button from '../../../components/Button.vue';
import FloatingPanel from './FloatingPanel.vue';

defineProps<{ selection: Box; monitor: Box }>();

defineEmits<{ cancel: [] }>();

const { t } = useI18n();
</script>

<template>
  <FloatingPanel :selection="selection" :monitor="monitor" role="status">
    <span class="reading">{{ t('overlay.readingText') }}</span>
    <Button @click="$emit('cancel')">{{ t('overlay.readingCancel') }}</Button>
  </FloatingPanel>
</template>

<style scoped>
.reading {
  margin-inline: 6px 10px;
  font-size: 13px;
  white-space: nowrap;
}
</style>
