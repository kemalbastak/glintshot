<script setup lang="ts">
import { nextTick, shallowRef, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import PopMenu from './PopMenu.vue';
import PlacedPopover from './PlacedPopover.vue';

defineProps<{ anchor: Element | null; name: string; isFirst: boolean; isLast: boolean }>();

const emit = defineEmits<{
  rename: [];
  move: [by: 1 | -1];
  remove: [];
  dismiss: [];
  lost: [];
}>();

const { t } = useI18n();
const isAsking = shallowRef(false);
const question = useTemplateRef<HTMLElement>('question');

async function ask(): Promise<void> {
  isAsking.value = true;
  await nextTick();
  question.value?.querySelector('button')?.focus();
}

function keyDown(event: KeyboardEvent): void {
  event.stopPropagation();
  if (event.key !== 'Escape') return;
  event.preventDefault();
  emit('dismiss');
}
</script>

<template>
  <PlacedPopover v-if="isAsking" :anchor="anchor" @dismiss="$emit('dismiss')" @lost="$emit('lost')">
    <div
      ref="question"
      class="question"
      role="alertdialog"
      :aria-label="`${t('shelf.section.delete')}: ${name}`"
      aria-describedby="shelf-section-question"
      @keydown="keyDown"
    >
      <p class="question__name">{{ name }}</p>
      <p id="shelf-section-question" class="question__help">{{ t('shelf.section.deleteHelp') }}</p>
      <div class="question__buttons">
        <Button @click="$emit('dismiss')">{{ t('action.cancel') }}</Button>
        <Button variant="danger" @click="$emit('remove')">{{ t('action.delete') }}</Button>
      </div>
    </div>
  </PlacedPopover>
  <PopMenu
    v-else
    :anchor="anchor"
    :label="t('shelf.section.menu')"
    @dismiss="$emit('dismiss')"
    @lost="$emit('lost')"
  >
    <button type="button" tabindex="0" role="menuitem" @click="$emit('rename')">
      {{ t('shelf.section.rename') }}
    </button>
    <button v-if="!isFirst" type="button" tabindex="0" role="menuitem" @click="$emit('move', -1)">
      {{ t('shelf.section.moveLeft') }}
    </button>
    <button v-if="!isLast" type="button" tabindex="0" role="menuitem" @click="$emit('move', 1)">
      {{ t('shelf.section.moveRight') }}
    </button>
    <button type="button" tabindex="0" role="menuitem" @click="ask">
      {{ t('shelf.section.delete') }}
    </button>
  </PopMenu>
</template>

<style scoped>
.question {
  padding: 8px;
  font-size: 13px;
}

.question__name,
.question__help {
  margin: 0;
  overflow-wrap: anywhere;
}

.question__name {
  font-weight: 600;
}

.question__help {
  margin-block: 4px 12px;
  color: var(--text-secondary);
}

.question__buttons {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
</style>
