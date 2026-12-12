<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import type { ViewSize } from '../../../annotation';
import Button from '../../../components/Button.vue';
import IconButton from '../../../components/IconButton.vue';
import { formatShortcut } from '../../../i18n/shortcuts';
import type { EditorExportAction, Platform } from '../../../ipc/types';

const props = defineProps<{
  size: ViewSize;
  zoom: number;
  platform: Platform;
  disabled: boolean;
}>();

defineEmits<{
  zoomOut: [];
  zoomFit: [];
  zoomIn: [];
  export: [action: EditorExportAction];
}>();

const { t } = useI18n();

const sizeZoom = computed(() =>
  t('editor.sizeZoom', {
    w: props.size.width,
    h: props.size.height,
    zoom: Math.round(props.zoom * 100),
  }),
);

const shortcuts = computed(() => {
  const { platform } = props;
  const saveAs =
    platform === 'macos' ? (['shift', 'mod', 'S'] as const) : (['mod', 'shift', 'S'] as const);
  return {
    copy: formatShortcut(['mod', 'C'], platform),
    saveAs: formatShortcut(saveAs, platform),
    save: formatShortcut(['mod', 'S'], platform),
  };
});
</script>

<template>
  <div class="bottom-bar">
    <span class="size-zoom" data-test="size-zoom">{{ sizeZoom }}</span>
    <IconButton icon="zoomOut" :label="t('editor.zoomOut')" @click="$emit('zoomOut')" />
    <IconButton icon="zoomFit" :label="t('editor.zoomFit')" @click="$emit('zoomFit')" />
    <IconButton icon="zoomIn" :label="t('editor.zoomIn')" @click="$emit('zoomIn')" />
    <span class="spacer" aria-hidden="true" />
    <Button class="action" :disabled="disabled" @click="$emit('export', 'copy')">
      {{ t('action.copy') }} <span class="shortcut">{{ shortcuts.copy }}</span>
    </Button>
    <Button class="action" :disabled="disabled" @click="$emit('export', 'saveAs')">
      {{ t('action.saveAs') }} <span class="shortcut">{{ shortcuts.saveAs }}</span>
    </Button>
    <Button class="action" variant="primary" :disabled="disabled" @click="$emit('export', 'save')">
      {{ t('action.save') }} <span>{{ shortcuts.save }}</span>
    </Button>
  </div>
</template>

<style scoped>
.bottom-bar {
  display: flex;
  flex: none;
  align-items: center;
  gap: 6px;
  block-size: 56px;
  padding-inline: 16px;
  border-block-start: 1px solid var(--border-subtle);
  background: var(--surface-chrome);
  color: var(--text-primary);
}

.size-zoom {
  margin-inline-end: 6px;
  color: var(--text-secondary);
  font-size: 13px;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.spacer {
  flex: 1;
}

.action {
  min-block-size: var(--hit-40);
}

.action:enabled .shortcut {
  color: var(--text-muted);
}
</style>
