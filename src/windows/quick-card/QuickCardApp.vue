<script setup lang="ts">
import { useTemplateRef } from 'vue';
import QuickCard from './components/QuickCard.vue';
import ToastStack from './components/ToastStack.vue';
import { useQuickCard } from './use-quick-card';

const content = useTemplateRef<HTMLElement>('content');
const {
  card,
  cardError,
  toasts,
  act,
  dragCard,
  hoverCard,
  moveOnCard,
  hoverToast,
  dismissToast,
  runToastAction,
} = useQuickCard(content);
</script>

<template>
  <div ref="content" class="content">
    <ToastStack
      v-if="toasts.length > 0"
      :toasts="toasts"
      @hover="hoverToast"
      @action="runToastAction"
      @dismiss="dismissToast"
    />
    <QuickCard
      v-if="card"
      :card="card"
      :error="cardError"
      @action="act"
      @drag="dragCard"
      @mouseenter="hoverCard(true)"
      @mousemove="moveOnCard"
      @mouseleave="hoverCard(false)"
    />
  </div>
</template>

<style>
html,
body {
  background: transparent;
  overflow: hidden;
}

.content {
  position: absolute;
  inset-block-start: 0;
  inset-inline-start: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
  inline-size: 380px;
  -webkit-user-select: none;
  user-select: none;
  cursor: default;
}
</style>
