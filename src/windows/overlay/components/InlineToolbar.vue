<script setup lang="ts">
import { computed, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import IconButton from '../../../components/IconButton.vue';
import ColorStrokePopover from '../../../annotation-ui/ColorStrokePopover.vue';
import { placeToolbar, pxStyle } from '../../../annotation-ui/placement';
import { toolItems } from '../../../annotation-ui/toolbar-items';
import type { Box, EngineSnapshot, StrokeLevel, ToolId } from '../../../annotation';
import type { FinishAction } from '../../../ipc/types';
import { OVERLAY_TOOLS } from '../selection/keyboard';
import { useElementSize } from '../use-overlay';

const props = defineProps<{ selection: Box; monitor: Box; snapshot: EngineSnapshot }>();

defineEmits<{
  cancel: [];
  tool: [tool: ToolId];
  color: [hex: string];
  stroke: [stroke: StrokeLevel];
  undo: [];
  finish: [action: FinishAction];
}>();

const { t } = useI18n();
const root = useTemplateRef<HTMLElement>('root');
const size = useElementSize(root);
const position = computed(() => pxStyle(placeToolbar(props.selection, size.value, props.monitor)));
</script>

<template>
  <div
    ref="root"
    class="toolbar"
    role="toolbar"
    :aria-label="t('overlay.toolbar')"
    :style="position"
  >
    <IconButton icon="cancel" :label="t('overlay.cancel')" @click="$emit('cancel')" />
    <span class="separator" aria-hidden="true" />
    <IconButton
      v-for="{ tool, pressed } in toolItems(OVERLAY_TOOLS, snapshot.tool)"
      :key="tool"
      :icon="tool"
      :label="t(`tool.${tool}`)"
      :pressed="pressed"
      @click="$emit('tool', tool)"
    />
    <span class="separator" aria-hidden="true" />
    <ColorStrokePopover
      :color="snapshot.style.color"
      :stroke="snapshot.style.stroke"
      :monitor="monitor"
      @color="$emit('color', $event)"
      @stroke="$emit('stroke', $event)"
    />
    <span class="separator" aria-hidden="true" />
    <IconButton
      icon="undo"
      :label="t('action.undo')"
      :disabled="!snapshot.canUndo"
      @click="$emit('undo')"
    />
    <span class="separator" aria-hidden="true" />
    <IconButton icon="pin" :label="t('action.pin')" @click="$emit('finish', 'pin')" />
    <IconButton icon="save" :label="t('action.save')" @click="$emit('finish', 'save')" />
    <IconButton icon="copy" :label="t('action.copy')" @click="$emit('finish', 'copy')" />
    <Button class="done" variant="primary" @click="$emit('finish', 'done')">
      {{ t('action.done') }}
    </Button>
  </div>
</template>

<style scoped>
.toolbar {
  position: absolute;
  display: flex;
  align-items: center;
  gap: 2px;
  inline-size: max-content;
  padding-block: 6px;
  padding-inline: 8px;
  border: 1px solid var(--border-panel);
  border-radius: var(--r-12);
  background: var(--surface-panel);
  box-shadow: var(--shadow-toolbar);
  color: var(--text-primary);
}

.separator {
  flex: none;
  inline-size: 1px;
  block-size: 22px;
  margin-inline: 4px;
  background: var(--border-strong);
}

.done {
  min-block-size: var(--hit-36);
  margin-inline-start: 6px;
  font-size: 14px;
  font-weight: 700;
}
</style>
