<script setup lang="ts">
import { onMounted, shallowRef, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import ModalDialog from '../../../components/ModalDialog.vue';
import { invokeCommand } from '../../../ipc/commands';
import { shownError } from '../../../ipc/errors';
import type { AppRefView, CommandErrorView } from '../../../ipc/types';
import { useSettingsStore } from '../../../stores/settings';
import { useShortcutText } from '../shortcut-text';

const props = defineProps<{ excluded: readonly AppRefView[] }>();

const emit = defineEmits<{ close: [] }>();

const PLACEHOLDERS = 4;

const { t } = useI18n();
const { commandErrorText } = useShortcutText();
const store = useSettingsStore();
const otherButton = useTemplateRef<InstanceType<typeof Button>>('otherButton');

const apps = shallowRef<AppRefView[] | null>(null);
const loadFailed = shallowRef(false);
const problem = shallowRef<string>();
let adding = false;

const isAdded = ({ id }: AppRefView): boolean => props.excluded.some((app) => app.id === id);

const reason = (error: CommandErrorView): string =>
  error.code === 'limit-reached' ? t('settings.clipboard.excludedFull') : commandErrorText(error);

async function load(): Promise<void> {
  loadFailed.value = false;
  try {
    apps.value = await invokeCommand('running_apps', {});
  } catch (e) {
    shownError('settings', e, new Set());
    loadFailed.value = true;
  }
}

function retry(): void {
  (otherButton.value?.$el as HTMLButtonElement | undefined)?.focus();
  void load();
}

async function add(request: () => Promise<CommandErrorView | null>): Promise<void> {
  if (adding) return;
  adding = true;
  problem.value = undefined;
  const error = await request();
  adding = false;
  if (!error) emit('close');
  else if (error.code !== 'dialog-cancelled') problem.value = reason(error);
}

async function pick(app: AppRefView): Promise<void> {
  if (!isAdded(app)) await add(() => store.apply({ op: 'addExcludedApp', value: app }));
}

onMounted(load);
</script>

<template>
  <ModalDialog
    :title="t('settings.clipboard.addTitle')"
    :body="t('settings.clipboard.addBody')"
    :error="problem"
    @cancel="emit('close')"
  >
    <div v-if="loadFailed" class="apps__failed">
      <p class="apps__error" role="alert">{{ t('settings.clipboard.appsError') }}</p>
      <Button @click="retry">{{ t('common.retry') }}</Button>
    </div>
    <ul v-else-if="!apps" class="apps" aria-busy="true">
      <li v-for="n in PLACEHOLDERS" :key="n" class="apps__placeholder" aria-hidden="true" />
    </ul>
    <p v-else-if="apps.length === 0" class="apps__empty">{{ t('settings.clipboard.appsEmpty') }}</p>
    <ul v-else class="apps">
      <li v-for="app in apps" :key="app.id">
        <button
          type="button"
          tabindex="0"
          class="apps__pick"
          :aria-disabled="isAdded(app) || undefined"
          @click="pick(app)"
        >
          <span class="apps__name" :title="app.name">{{ app.name }}</span>
          <span v-if="isAdded(app)" class="apps__added">{{ t('settings.clipboard.added') }}</span>
        </button>
      </li>
    </ul>
    <template #actions>
      <Button ref="otherButton" @click="add(store.pickExcludedApp)">
        {{ t('settings.clipboard.chooseOther') }}
      </Button>
    </template>
  </ModalDialog>
</template>

<style scoped>
.apps {
  display: flex;
  flex-direction: column;
  gap: 2px;
  max-block-size: 320px;
  margin-block: 12px 0;
  margin-inline: 0;
  padding: 0;
  overflow-y: auto;
  list-style: none;
}

.apps__placeholder {
  flex: none;
  block-size: var(--hit-40);
  border-radius: var(--r-8);
  background: var(--surface-control);
}

.apps__pick {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  inline-size: 100%;
  min-block-size: var(--hit-40);
  padding-block: 0;
  padding-inline: 12px;
  border: 0;
  border-radius: var(--r-8);
  background: transparent;
  color: var(--text-primary);
  font-size: 13px;
  text-align: start;
  cursor: pointer;
}

.apps__pick:hover:not([aria-disabled='true']) {
  background: var(--surface-selected);
}

.apps__pick:focus-visible {
  outline-offset: -2px;
}

.apps__pick[aria-disabled='true'] {
  color: var(--text-muted);
  cursor: default;
}

.apps__name {
  min-inline-size: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.apps__added {
  flex: none;
  font-size: 12px;
}

.apps__failed {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-block-start: 12px;
}

.apps__error,
.apps__empty {
  margin: 0;
}

.apps__error {
  color: var(--danger-text);
}

.apps__empty {
  margin-block-start: 12px;
  color: var(--text-muted);
}
</style>
