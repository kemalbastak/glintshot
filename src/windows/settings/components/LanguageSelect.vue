<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import Select from '../../../components/Select.vue';
import type { LanguageChoice, SettingsView } from '../../../ipc/types';

const props = defineProps<{ view: SettingsView }>();

const emit = defineEmits<{ change: [language: LanguageChoice] }>();

const { t } = useI18n();

const options = computed(() => [
  {
    value: 'system' as const,
    label: t('settings.general.languageSystem', { name: props.view.systemLanguageName }),
  },
  { value: 'en' as const, label: t('language.en') },
  { value: 'tr' as const, label: t('language.tr') },
]);

const selected = computed<LanguageChoice>({
  get: () => {
    const { language } = props.view.settings.general;
    const listed = options.value.find((option) => option.value === language);
    return listed?.value ?? props.view.resolvedLocale;
  },
  set: (language) => emit('change', language),
});
</script>

<template>
  <Select v-model="selected" :label="t('settings.general.appLanguage')" :options="options" />
</template>
