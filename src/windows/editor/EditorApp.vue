<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import { isField } from '../../annotation-ui/keys';
import Button from '../../components/Button.vue';
import BottomBar from './components/BottomBar.vue';
import CropBar from './components/CropBar.vue';
import EditorCanvas from './components/EditorCanvas.vue';
import EditorToolbar from './components/EditorToolbar.vue';
import InlineToast from './components/InlineToast.vue';
import type { EditorSession } from './session';
import { useEditor, useEditorKeys, useWindowBox } from './use-editor';

const props = defineProps<{ session: EditorSession }>();

const { t } = useI18n();
const state = useEditor(props.session);
const windowBox = useWindowBox();
useEditorKeys(props.session);

function keepFocus(event: MouseEvent): void {
  if (!isField(event.target)) event.preventDefault();
}
</script>

<template>
  <main v-if="state.phase === 'failed'" class="failure">
    <p v-if="state.failure" class="failure__text" role="alert">
      {{ t(state.failure.messageKey, { ...state.failure.params }) }}
    </p>
    <Button @click="session.close()">{{ t('action.close') }}</Button>
  </main>
  <main v-else class="editor" @mousedown="keepFocus">
    <EditorToolbar
      :snapshot="state.snapshot"
      :window-box="windowBox"
      @tool="session.selectTool($event)"
      @color="session.setColor($event)"
      @stroke-input="session.previewStroke($event)"
      @stroke="session.setStroke($event)"
      @arrow-style="session.setArrowStyle($event)"
      @undo="session.undo()"
      @redo="session.redo()"
    />
    <div class="stage">
      <EditorCanvas :session="session" />
      <CropBar
        v-if="state.crop"
        :crop="state.crop"
        @apply="session.applyCrop()"
        @cancel="session.cancelCrop()"
      />
      <InlineToast v-if="state.notice" :notice="state.notice" @dismiss="session.dismissNotice()" />
    </div>
    <BottomBar
      :size="state.size"
      :zoom="state.zoom"
      :platform="state.platform"
      :disabled="state.exporting || state.phase === 'loading'"
      @zoom-out="session.zoomOut()"
      @zoom-fit="session.zoomToFit()"
      @zoom-in="session.zoomIn()"
      @export="session.exportImage($event)"
    />
  </main>
</template>

<style scoped>
.editor {
  position: fixed;
  inset: 0;
  display: flex;
  flex-direction: column;
  -webkit-user-select: none;
  user-select: none;
}

.editor :deep(:is(input, textarea)) {
  -webkit-user-select: text;
  user-select: text;
}

.stage {
  position: relative;
  flex: 1;
  min-block-size: 0;
}

.failure {
  position: fixed;
  inset: 0;
  display: grid;
  align-content: center;
  justify-items: center;
  gap: 16px;
  padding: 24px;
  background: var(--surface-canvas);
}

.failure__text {
  margin: 0;
  color: var(--text-primary);
  text-align: center;
}
</style>
