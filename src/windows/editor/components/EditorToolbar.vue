<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import type { ArrowStyle, Box, EngineSnapshot, ToolId } from '../../../annotation';
import ArrowStyleControl from '../../../annotation-ui/ArrowStyleControl.vue';
import ColorStrokePopover from '../../../annotation-ui/ColorStrokePopover.vue';
import { toolItems } from '../../../annotation-ui/toolbar-items';
import IconButton from '../../../components/IconButton.vue';
import StrokeSlider from '../../../components/StrokeSlider.vue';
import SwatchRow from '../../../components/SwatchRow.vue';
import { EDITOR_TOOLS } from '../keyboard';

const props = defineProps<{ snapshot: EngineSnapshot; windowBox: Box }>();

defineEmits<{
  tool: [tool: ToolId];
  color: [hex: string];
  strokeInput: [pt: number];
  stroke: [pt: number];
  arrowStyle: [style: ArrowStyle];
  undo: [];
  redo: [];
}>();

const { t } = useI18n();
const stroke = computed(() => props.snapshot.selectedStroke ?? props.snapshot.style.stroke);
</script>

<template>
  <div class="toolbar">
    <div
      class="toolbar__row"
      :class="{ 'toolbar__row--arrow': snapshot.selectedArrow }"
      role="toolbar"
      :aria-label="t('editor.toolbar')"
    >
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
        :stroke="stroke"
        :monitor="windowBox"
        @color="$emit('color', $event)"
        @stroke-input="$emit('strokeInput', $event)"
        @stroke="$emit('stroke', $event)"
      />
      <span class="separator" aria-hidden="true" />
      <StrokeSlider
        class="toolbar__stroke"
        floating-sample
        :label="t('popover.stroke')"
        :value="stroke"
        @input="$emit('strokeInput', $event)"
        @change="$emit('stroke', $event)"
      />
      <template v-if="snapshot.selectedArrow">
        <span class="separator" aria-hidden="true" />
        <ArrowStyleControl
          :arrow-style="snapshot.selectedArrow"
          @arrow-style="$emit('arrowStyle', $event)"
        />
      </template>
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
  position: relative;
  z-index: 1;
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

.toolbar__row--arrow {
  gap: clamp(0px, (100vw - 1012px) / 22, 4px);
}

.toolbar__stroke {
  min-inline-size: 108px;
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
