<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, shallowRef, useTemplateRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import type { SettingsJsonV1, SettingsView } from '../../../ipc/types';
import { useSettingsStore } from '../../../stores/settings';
import { usePlatform } from '../../platform';
import { SHORTCUT_ROWS, useShortcutText } from '../shortcut-text';
import { useRecorder } from '../use-recorder';
import SettingsSection from './SettingsSection.vue';
import ShortcutRow from './ShortcutRow.vue';
import ToolKeyGrid from './ToolKeyGrid.vue';

const props = defineProps<{ view: SettingsView }>();

const UNDO_MS = 8_000;

const { t } = useI18n();
const { shortcutName, note, errorText } = useShortcutText();
const store = useSettingsStore();
const recorder = useRecorder();
const side = usePlatform() === 'macos' ? 'mac' : 'win';

const shortcuts = computed(() => props.view.settings.shortcuts);
const replaced = shallowRef<SettingsJsonV1['shortcuts'] | null>(null);
const resetButton = useTemplateRef<InstanceType<typeof Button>>('resetButton');
let offerEnds: number | undefined;

function endOffer(): void {
  window.clearTimeout(offerEnds);
  replaced.value = null;
}

function offerUndo(previous: SettingsJsonV1['shortcuts']): void {
  endOffer();
  replaced.value = previous;
  offerEnds = window.setTimeout(endOffer, UNDO_MS);
}

async function reset(): Promise<void> {
  if (recorder.state.value.kind === 'saving') return;
  recorder.cancel();
  const previous = replaced.value ?? shortcuts.value;
  if ((await store.apply({ op: 'resetShortcuts' })) === null) offerUndo(previous);
}

async function undo(): Promise<void> {
  const previous = replaced.value;
  if (!previous) return;
  endOffer();
  if ((await store.apply({ op: 'restoreShortcuts', value: previous })) !== null) {
    offerUndo(previous);
    return;
  }
  await nextTick();
  (resetButton.value?.$el as HTMLButtonElement | undefined)?.focus();
}

watch(() => recorder.state.value.kind === 'recording', endOffer);
onBeforeUnmount(endOffer);
</script>

<template>
  <div class="shortcuts">
    <SettingsSection :title="t('shortcuts.global')">
      <p class="shortcuts__help">{{ t('shortcuts.globalHelp') }}</p>
      <ShortcutRow
        v-for="id in SHORTCUT_ROWS"
        :key="id"
        :name="shortcutName(id)"
        :stored="shortcuts[id][side]"
        :note="note(id)"
        :state="recorder.stateOf({ kind: 'shortcut', id })"
        :error="errorText(recorder.stateOf({ kind: 'shortcut', id }))"
        @start="recorder.start({ kind: 'shortcut', id })"
        @stop="recorder.stop()"
        @cancel="recorder.cancel()"
        @use-anyway="recorder.useAnyway()"
      />
    </SettingsSection>

    <SettingsSection :title="t('shortcuts.tools')">
      <ToolKeyGrid
        :keys="shortcuts.tools"
        :state-of="(id) => recorder.stateOf({ kind: 'tool', id })"
        @start="recorder.start({ kind: 'tool', id: $event })"
        @stop="recorder.stop()"
        @cancel="recorder.cancel()"
      />
    </SettingsSection>

    <div class="shortcuts__footer">
      <p class="shortcuts__undo" role="status">
        <template v-if="replaced">
          {{ t('shortcuts.resetDone') }}
          <Button @click="undo">{{ t('shortcuts.undo') }}</Button>
        </template>
      </p>
      <Button ref="resetButton" @click="reset">{{ t('shortcuts.reset') }}</Button>
    </div>
  </div>
</template>

<style scoped>
.shortcuts {
  display: flex;
  flex-direction: column;
  gap: 20px;
}

.shortcuts__help {
  margin-block: 0 6px;
  margin-inline: 0;
  color: var(--text-muted);
  font-size: 12px;
}

.shortcuts__footer {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 12px;
}

.shortcuts__undo {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 12px;
  margin: 0;
  color: var(--text-secondary);
  font-size: 13px;
}
</style>
