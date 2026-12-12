<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import Toast from '../../../components/Toast.vue';
import type { ToastEntry } from '../use-quick-card';

defineProps<{ toasts: readonly ToastEntry[] }>();

defineEmits<{
  hover: [id: number, hovering: boolean];
  action: [id: number];
  dismiss: [id: number];
}>();

const { t } = useI18n();
</script>

<template>
  <ul class="stack">
    <li
      v-for="{ toast, error } in toasts"
      :key="toast.id"
      class="stack__item"
      data-test="toast"
      @mouseenter="$emit('hover', toast.id, true)"
      @mouseleave="$emit('hover', toast.id, false)"
    >
      <Toast
        class="stack__toast"
        :toast="toast"
        @action="$emit('action', $event)"
        @dismiss="$emit('dismiss', $event)"
      />
      <p v-if="error" class="stack__error" role="alert">
        {{ t(error.messageKey, { ...error.params }) }}
      </p>
    </li>
  </ul>
</template>

<style scoped>
.stack {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.stack__item {
  border: 1px solid var(--border-panel);
  border-radius: var(--r-12);
  background: var(--surface-panel);
}

.stack__item .stack__toast {
  border: 0;
  background: transparent;
  box-shadow: none;
}

.stack__error {
  margin: 0;
  padding-block-end: 10px;
  padding-inline: 12px;
  color: var(--danger-text);
  font-size: 13px;
}
</style>
