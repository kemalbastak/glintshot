<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import type { Box, EngineSnapshot, StrokeLevel, ToolId } from '../../../annotation';
import ColorStrokePopover from '../../../annotation-ui/ColorStrokePopover.vue';
import { toolItems } from '../../../annotation-ui/toolbar-items';
import IconButton from '../../../components/IconButton.vue';
import StrokeButtons from '../../../components/StrokeButtons.vue';
import SwatchRow from '../../../components/SwatchRow.vue';
import { EDITOR_TOOLS } from '../keyboard';

defineProps<{ snapshot: EngineSnapshot; windowBox: Box }>();

defineEmits<{
  tool: [tool: ToolId];
  color: [hex: string];
  stroke: [stroke: StrokeLevel];
  undo: [];
  redo: [];
}>();

const { t } = useI18n();
</script>

<template>
  <div class="toolbar">
    <div class="toolbar__row" role="toolbar" :aria-label="t('editor.toolbar')">
      <IconButton
        v-for="{ tool, pressed } in toolItems(EDITOR_TOOLS, snapshot.tool)"
        :key="tool"
        size="lg"
        :icon="tool"
        :label="t(`tool.${tool}`)"
        :pressed="pressed"
        @click="$emit('tool', tool)"
      />
      <span class="separator" aria-hidden="true" />
      <SwatchRow :color="snapshot.style.color" @color="$emit('color', $event)" />
      <ColorStrokePopover
        :color="snapshot.style.color"
        :stroke="snapshot.style.stroke"
        :monitor="windowBox"
        @color="$emit('color', $event)"
        @stroke="$emit('stroke', $event)"
      />
      <span class="separator" aria-hidden="true" />
      <StrokeButtons :stroke="snapshot.style.stroke" @stroke="$emit('stroke', $event)" />
      <span class="spacer" aria-hidden="true" />
      <IconButton
        icon="undo"
        :label="t('action.undo')"
        :disabled="!snapshot.canUndo"
        @click="$emit('undo')"
      />
      <IconButton
        icon="redo"
        :label="t('action.redo')"
        :disabled="!snapshot.canRedo"
        @click="$emit('redo')"
      />
    </div>
  </div>
</template>

<style scoped>
.toolbar {
  flex: none;
  block-size: 56px;
  border-block-end: 1px solid var(--border-subtle);
  background: var(--surface-chrome);
  color: var(--text-primary);
}

.toolbar__row {
  display: flex;
  align-items: center;
  --option-gap: 0;
  gap: clamp(0px, (100vw - 900px) / 20, 4px);
  block-size: 100%;
  padding-inline: 6px;
  overflow: auto hidden;
  scrollbar-width: thin;
}

.separator {
  flex: none;
  inline-size: 1px;
  block-size: 26px;
  margin-inline: 2px;
  background: var(--border-strong);
}

.spacer {
  flex: 1;
}
</style>
