<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import Icon from '../../../components/Icon.vue';
import type { PermissionView } from '../../../ipc/types';

defineProps<{ permission: PermissionView }>();

defineEmits<{ openSettings: [] }>();

const { t } = useI18n();
</script>

<template>
  <div class="permission" role="status" data-test="permission">
    <span v-if="permission.screenRecording === 'granted'" class="permission__granted">
      <Icon name="check" :size="14" />
      {{ t('settings.general.granted') }}
    </span>
    <span v-else-if="permission.screenRecording === 'notRequired'">
      {{ t('settings.general.notRequired') }}
    </span>
    <template v-else>
      <span class="permission__missing">{{ t('settings.general.notGranted') }}</span>
      <Button @click="$emit('openSettings')">{{ t('settings.general.openSystemSettings') }}</Button>
    </template>
  </div>
</template>

<style scoped>
.permission {
  display: flex;
  align-items: center;
  gap: 12px;
  font-size: 13px;
}

.permission__granted {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--success);
}

.permission__missing {
  color: var(--warning-text);
}
</style>
