<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import IconButton from '../../../components/IconButton.vue';
import ArrowStyleControl from '../../../annotation-ui/ArrowStyleControl.vue';
import ColorStrokePopover from '../../../annotation-ui/ColorStrokePopover.vue';
import { toolItems } from '../../../annotation-ui/toolbar-items';
import type { ArrowStyle, Box, EngineSnapshot, ToolId } from '../../../annotation';
import type { FinishAction } from '../../../ipc/types';
import { OVERLAY_TOOLS } from '../selection/keyboard';
import FloatingPanel from './FloatingPanel.vue';

defineProps<{ selection: Box; monitor: Box; snapshot: EngineSnapshot }>();

defineEmits<{
  cancel: [];
  tool: [tool: ToolId];
  color: [hex: string];
  strokeInput: [pt: number];
  stroke: [pt: number];
  arrowStyle: [style: ArrowStyle];
  undo: [];
  finish: [action: FinishAction];
}>();

const { t } = useI18n();
</script>

<template>
  <FloatingPanel
    :selection="selection"
    :monitor="monitor"
    role="toolbar"
    :aria-label="t('overlay.toolbar')"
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
      :stroke="snapshot.selectedStroke ?? snapshot.style.stroke"
      :monitor="monitor"
      @color="$emit('color', $event)"
      @stroke-input="$emit('strokeInput', $event)"
      @stroke="$emit('stroke', $event)"
    />
    <template v-if="snapshot.selectedArrow">
      <span class="separator" aria-hidden="true" />
      <ArrowStyleControl
        :arrow-style="snapshot.selectedArrow"
        @arrow-style="$emit('arrowStyle', $event)"
      />
    </template>
    <span class="separator" aria-hidden="true" />
    <IconButton
      icon="undo"
      :label="t('action.undo')"
      :disabled="!snapshot.canUndo"
      @click="$emit('undo')"
    />
    <span class="separator" aria-hidden="true" />
    <IconButton icon="ocr" :label="t('action.ocrCopy')" @click="$emit('finish', 'ocr')" />
    <IconButton icon="pin" :label="t('action.pin')" @click="$emit('finish', 'pin')" />
    <IconButton icon="save" :label="t('action.save')" @click="$emit('finish', 'save')" />
    <IconButton icon="copy" :label="t('action.copy')" @click="$emit('finish', 'copy')" />
    <Button class="done" variant="primary" @click="$emit('finish', 'done')">
      {{ t('action.done') }}
    </Button>
  </FloatingPanel>
</template>

<style scoped>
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
