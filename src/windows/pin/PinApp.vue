<script setup lang="ts">
import { useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import { shotUrl } from '../../ipc/frame-url';
import { usePin } from './use-pin';

const { t } = useI18n();
const root = useTemplateRef<HTMLElement>('root');
const {
  view,
  failure,
  opacity,
  imageFailed,
  wheel,
  pointerDown,
  pointerMove,
  pointerReleased,
  openMenu,
  act,
} = usePin(root);
</script>

<template>
  <main
    ref="root"
    class="pin"
    @wheel.prevent="wheel"
    @pointerdown="pointerDown"
    @pointermove="pointerMove"
    @pointerup="pointerReleased"
    @pointercancel="pointerReleased"
    @contextmenu.prevent="openMenu"
    @dblclick="act('edit')"
  >
    <p v-if="failure" class="pin__failure" role="alert">
      {{ t(failure.messageKey, { ...failure.params }) }}
    </p>
    <img
      v-else-if="view"
      class="pin__image"
      :src="shotUrl(view.shotId, false)"
      :alt="t('pin.image')"
      :style="{ opacity: opacity / 100 }"
      draggable="false"
      @error="imageFailed"
    />
  </main>
</template>

<style>
html,
body {
  background: transparent;
}
</style>

<style scoped>
.pin {
  position: fixed;
  inset: 0;
  overflow: hidden;
  cursor: default;
  -webkit-user-select: none;
  user-select: none;
}

.pin__image {
  display: block;
  inline-size: 100%;
  block-size: 100%;
}

.pin__failure {
  display: grid;
  place-items: center;
  block-size: 100%;
  margin: 0;
  padding: 8px;
  background: var(--surface-panel);
  color: var(--text-primary);
  text-align: center;
}
</style>
