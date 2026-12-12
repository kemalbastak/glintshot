<script setup lang="ts">
import { ref, useId, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import SettingsRow from './SettingsRow.vue';

const props = defineProps<{ pattern: string; invalid: boolean }>();

const emit = defineEmits<{ change: [pattern: string] }>();

const { t } = useI18n();
const helpId = useId();
const errorId = useId();
const draft = ref(props.pattern);

watch(
  () => props.pattern,
  (pattern) => {
    draft.value = pattern;
  },
);
</script>

<template>
  <SettingsRow
    :label="t('settings.general.pattern')"
    :help="t('settings.general.patternHelp')"
    :help-id="helpId"
    :error="invalid ? t('settings.general.patternInvalid') : undefined"
    :error-id="errorId"
  >
    <input
      v-model="draft"
      type="text"
      class="pattern"
      maxlength="200"
      autocomplete="off"
      spellcheck="false"
      :aria-label="t('settings.general.pattern')"
      :aria-invalid="invalid"
      :aria-describedby="invalid ? `${errorId} ${helpId}` : helpId"
      @change="emit('change', draft)"
    />
  </SettingsRow>
</template>

<style scoped>
.pattern {
  flex: 0 1 260px;
  min-inline-size: 0;
  min-block-size: var(--hit-36);
  padding-block: 0;
  padding-inline: 10px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-6);
  background: var(--surface-control);
  color: var(--text-primary);
  font-size: 13px;
}

.pattern[aria-invalid='true'] {
  border-color: var(--danger-text);
}
</style>
