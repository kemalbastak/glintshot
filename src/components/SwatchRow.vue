<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { PALETTE } from '../annotation';

const props = defineProps<{ color: string }>();

defineEmits<{ color: [hex: string] }>();

const { t } = useI18n();
const names = Object.keys(PALETTE) as Array<keyof typeof PALETTE>;
const colorValue = (hex: string): number => parseInt(hex.slice(1), 16);
const current = computed(() =>
  names.find((name) => colorValue(PALETTE[name]) === colorValue(props.color)),
);
</script>

<template>
  <div class="swatches" role="group" :aria-label="t('popover.colors')">
    <button
      v-for="name in names"
      :key="name"
      type="button"
      tabindex="0"
      class="swatch"
      data-color
      :aria-label="t(`color.${name}`)"
      :aria-pressed="current === name"
      @click="$emit('color', PALETTE[name])"
    >
      <span class="swatch__fill" :style="{ background: PALETTE[name] }" />
    </button>
  </div>
</template>

<style scoped>
.swatches {
  display: flex;
  flex: none;
  gap: var(--option-gap, 2px);
}

.swatch {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  inline-size: var(--hit-36);
  block-size: var(--hit-36);
  padding: 0;
  border: 0;
  border-radius: var(--r-8);
  background: transparent;
  cursor: pointer;
}

.swatch:hover {
  background: var(--surface-selected);
}

.swatch__fill {
  inline-size: 24px;
  block-size: 24px;
  border: 1px solid var(--swatch-ring);
  border-radius: 50%;
}

.swatch[aria-pressed='true'] .swatch__fill {
  border-color: transparent;
  box-shadow: 0 0 0 2px var(--handle-fill);
}
</style>
