<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import type { ArrowStyle } from '../annotation';
import IconButton from '../components/IconButton.vue';
import type { IconName } from '../components/icons';

defineProps<{ arrowStyle: ArrowStyle }>();

defineEmits<{ arrowStyle: [style: ArrowStyle] }>();

const { t } = useI18n();

const styles: ReadonlyArray<{ style: ArrowStyle; icon: IconName }> = [
  { style: 'straight', icon: 'arrowStraight' },
  { style: 'curved', icon: 'arrowCurved' },
  { style: 'double', icon: 'arrowDouble' },
];
</script>

<template>
  <div class="arrow-styles" role="group" :aria-label="t('arrowStyle.label')">
    <IconButton
      v-for="{ style, icon } in styles"
      :key="style"
      :icon="icon"
      :label="t(`arrowStyle.${style}`)"
      :pressed="style === arrowStyle"
      @click="$emit('arrowStyle', style)"
    />
  </div>
</template>

<style scoped>
.arrow-styles {
  display: flex;
  flex: none;
  gap: var(--option-gap, 2px);
}
</style>
