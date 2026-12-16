<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import Icon from '../../../components/Icon.vue';
import type { ShelfSectionView } from '../../../ipc/types';
import PopMenu from './PopMenu.vue';

defineProps<{
  anchor: Element | null;
  sections: readonly ShelfSectionView[];
  current: number | null;
}>();

defineEmits<{ pick: [section: number | null]; create: []; dismiss: []; lost: [] }>();

const { t } = useI18n();
</script>

<template>
  <PopMenu
    :anchor="anchor"
    over
    :label="t('shelf.section.choose')"
    @dismiss="$emit('dismiss')"
    @lost="$emit('lost')"
  >
    <button
      v-for="section in sections"
      :key="section.id"
      type="button"
      tabindex="0"
      role="menuitemradio"
      :aria-checked="section.id === current"
      @click="$emit('pick', section.id)"
    >
      <span class="name">{{ section.name }}</span>
      <Icon v-if="section.id === current" name="check" :size="14" />
    </button>
    <button
      type="button"
      tabindex="0"
      role="menuitemradio"
      :aria-checked="current === null"
      @click="$emit('pick', null)"
    >
      <span class="name">{{ t('shelf.section.none') }}</span>
      <Icon v-if="current === null" name="check" :size="14" />
    </button>
    <button type="button" tabindex="0" role="menuitem" @click="$emit('create')">
      <span class="name">{{ t('shelf.section.newItem') }}</span>
    </button>
  </PopMenu>
</template>

<style scoped>
.name {
  flex: 1;
  min-inline-size: 0;
  overflow-wrap: anywhere;
}
</style>
