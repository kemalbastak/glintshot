<script setup lang="ts">
import { computed, nextTick, shallowRef, useId, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import IconButton from '../../../components/IconButton.vue';
import { MAX_EXCLUDED_APPS } from '../../../ipc/guards';
import type { AppRefView } from '../../../ipc/types';
import { useSettingsStore } from '../../../stores/settings';
import AddAppDialog from './AddAppDialog.vue';

const props = defineProps<{ apps: readonly AppRefView[] }>();

const { t } = useI18n();
const store = useSettingsStore();
const labelId = useId();
const fullId = useId();
const list = useTemplateRef<HTMLUListElement>('list');
const addButton = useTemplateRef<InstanceType<typeof Button>>('addButton');

const isAdding = shallowRef(false);
const isRemoving = shallowRef(false);
const isFull = computed(() => props.apps.length >= MAX_EXCLUDED_APPS);

async function remove(id: string, index: number): Promise<void> {
  isRemoving.value = true;
  await store.apply({ op: 'removeExcludedApp', value: { id } });
  isRemoving.value = false;
  await nextTick();
  const atSamePlace = list.value?.querySelectorAll('button')[index];
  (atSamePlace ?? (addButton.value?.$el as HTMLButtonElement | undefined))?.focus();
}
</script>

<template>
  <div class="excluded">
    <span :id="labelId">{{ t('settings.clipboard.excluded') }}</span>
    <ul ref="list" class="excluded__list" :aria-labelledby="labelId" data-test="excluded">
      <li v-if="apps.length === 0" class="excluded__row excluded__row--empty">
        {{ t('settings.clipboard.excludedEmpty') }}
      </li>
      <li v-for="(app, index) in apps" :key="app.id" class="excluded__row">
        <span class="excluded__name" :title="app.id">{{ app.name }}</span>
        <IconButton
          class="excluded__remove"
          icon="close"
          :label="t('settings.clipboard.remove', { name: app.name })"
          :disabled="isRemoving"
          @click="remove(app.id, index)"
        />
      </li>
    </ul>
    <Button
      ref="addButton"
      class="excluded__add"
      :disabled="isFull"
      :aria-describedby="isFull ? fullId : undefined"
      @click="isAdding = true"
    >
      {{ t('settings.clipboard.add') }}
    </Button>
    <p v-if="isFull" :id="fullId" class="excluded__help">
      {{ t('settings.clipboard.excludedFull') }}
    </p>
    <AddAppDialog v-if="isAdding" :excluded="apps" @close="isAdding = false" />
  </div>
</template>

<style scoped>
.excluded {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-block-start: 12px;
  font-size: 14px;
}

.excluded__list {
  max-block-size: calc(5 * var(--hit-40) + 2px);
  margin: 0;
  padding: 0;
  overflow-y: auto;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-8);
  list-style: none;
}

.excluded__row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  block-size: var(--hit-40);
  padding-inline: 12px 2px;
  font-size: 13px;
}

.excluded__row:not(:last-child) {
  border-block-end: 1px solid var(--border-subtle);
}

.excluded__row--empty {
  color: var(--text-muted);
}

.excluded__name {
  min-inline-size: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.excluded__remove {
  color: var(--text-muted);
}

.excluded__remove:hover:enabled {
  color: var(--text-secondary);
}

.excluded__remove:focus-visible {
  outline-offset: -2px;
}

.excluded__add {
  align-self: flex-start;
}

.excluded__help {
  margin: 0;
  color: var(--text-muted);
  font-size: 12px;
}
</style>
