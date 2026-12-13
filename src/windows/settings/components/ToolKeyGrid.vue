<script setup lang="ts">
import type { SettingsJsonV1, ToolShortcutName } from '../../../ipc/types';
import type { RecorderState } from '../recorder';
import { TOOL_ROWS, useShortcutText } from '../shortcut-text';
import ShortcutRow from './ShortcutRow.vue';

defineProps<{
  keys: SettingsJsonV1['shortcuts']['tools'];
  stateOf: (tool: ToolShortcutName) => RecorderState;
}>();

defineEmits<{ start: [tool: ToolShortcutName]; stop: []; cancel: [] }>();

const { toolName, errorText } = useShortcutText();
</script>

<template>
  <div class="tools">
    <ShortcutRow
      v-for="tool in TOOL_ROWS"
      :key="tool"
      compact
      :name="toolName(tool)"
      :stored="keys[tool]"
      :state="stateOf(tool)"
      :error="errorText(stateOf(tool))"
      @start="$emit('start', tool)"
      @stop="$emit('stop')"
      @cancel="$emit('cancel')"
    />
  </div>
</template>

<style scoped>
.tools {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  column-gap: 28px;
}

.tools > .row:nth-last-child(2) {
  border-block-end: 0;
}
</style>
