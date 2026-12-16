<script setup lang="ts">
import { computed, shallowRef, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Icon from '../../../components/Icon.vue';
import PopMenu from './PopMenu.vue';

const props = defineProps<{ count: number; hasShortcut: boolean }>();

const emit = defineEmits<{ paste: []; clear: []; assign: []; leave: [] }>();

const { t } = useI18n();
const button = useTemplateRef<HTMLButtonElement>('button');
const isOpen = shallowRef(false);

const name = computed(() => t('shelf.queue.name', { n: props.count }, props.count));

function close(): void {
  isOpen.value = false;
  button.value?.focus();
}

function toggle(): void {
  if (isOpen.value) close();
  else isOpen.value = true;
}

function pick(action: 'paste' | 'clear' | 'assign'): void {
  isOpen.value = false;
  emit('leave');
  if (action === 'paste') emit('paste');
  else if (action === 'clear') emit('clear');
  else emit('assign');
}
</script>

<template>
  <div class="queue" data-region>
    <button
      ref="button"
      type="button"
      tabindex="0"
      class="queue__button"
      aria-haspopup="menu"
      :aria-expanded="isOpen"
      :aria-label="name"
      :title="name"
      @mousedown.prevent
      @click="toggle"
    >
      <Icon name="copy" :size="16" />
      <span class="queue__count">{{ count }}</span>
    </button>
    <PopMenu v-if="isOpen" :anchor="button" :label="name" @dismiss="close" @lost="isOpen = false">
      <button type="button" tabindex="0" role="menuitem" @click="pick('paste')">
        {{ t('shelf.queue.pasteNext') }}
      </button>
      <button type="button" tabindex="0" role="menuitem" @click="pick('clear')">
        {{ t('shelf.queue.clear') }}
      </button>
      <button
        v-if="!hasShortcut"
        type="button"
        tabindex="0"
        role="menuitem"
        @click="pick('assign')"
      >
        {{ t('shelf.queue.assign') }}
      </button>
    </PopMenu>
  </div>
</template>

<style scoped>
.queue {
  flex: none;
}

.queue__button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-inline-size: var(--hit-36);
  block-size: var(--hit-36);
  padding-block: 0;
  padding-inline: 8px;
  border: 0;
  border-radius: var(--r-pill);
  background: var(--surface-control);
  color: var(--text-primary);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  cursor: pointer;
}

.queue__button:hover,
.queue__button[aria-expanded='true'] {
  background: var(--surface-selected);
}

.queue__count {
  font-weight: 600;
}
</style>
