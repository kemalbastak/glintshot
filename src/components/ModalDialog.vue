<script setup lang="ts">
import { onBeforeUnmount, onMounted, useId, useTemplateRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from './Button.vue';

const props = withDefaults(
  defineProps<{
    title: string;
    body?: string;
    confirmLabel?: string;
    danger?: boolean;
    busy?: boolean;
    error?: string;
  }>(),
  { body: undefined, confirmLabel: undefined, danger: false, busy: false, error: undefined },
);

const emit = defineEmits<{ confirm: []; cancel: [] }>();

const CONTROLS = 'button:not(:disabled), input:not(:disabled), select:not(:disabled)';

const { t } = useI18n();
const titleId = useId();
const bodyId = useId();
const dialog = useTemplateRef<HTMLDialogElement>('dialog');
const cancelButton = useTemplateRef<InstanceType<typeof Button>>('cancelButton');
const confirmButton = useTemplateRef<InstanceType<typeof Button>>('confirmButton');
const opener = document.activeElement;

const controls = (): HTMLElement[] => [
  ...(dialog.value?.querySelectorAll<HTMLElement>(CONTROLS) ?? []),
];

const focusButton = (button: InstanceType<typeof Button> | null): void =>
  (button?.$el as HTMLButtonElement | undefined)?.focus();

function cancel(): void {
  if (!props.busy) emit('cancel');
}

function keepFocusInside(event: KeyboardEvent): void {
  const inside = controls();
  const [first, last] = [inside[0], inside.at(-1)];
  const focused = document.activeElement;
  if (focused !== dialog.value && focused !== (event.shiftKey ? first : last)) return;
  event.preventDefault();
  (event.shiftKey ? last : first)?.focus();
}

watch(
  () => props.busy,
  (busy) => {
    if (busy) dialog.value?.focus();
    else focusButton(confirmButton.value);
  },
  { flush: 'post' },
);

onMounted(() => {
  dialog.value?.showModal();
  if (props.danger) focusButton(cancelButton.value);
  else controls()[0]?.focus();
});

onBeforeUnmount(() => {
  dialog.value?.close();
  if (opener instanceof HTMLElement) opener.focus();
});
</script>

<template>
  <dialog
    ref="dialog"
    class="modal"
    tabindex="-1"
    :aria-labelledby="titleId"
    :aria-describedby="body ? bodyId : undefined"
    @cancel.prevent="cancel"
    @keydown.esc.prevent="cancel"
    @keydown.tab="keepFocusInside"
  >
    <h2 :id="titleId" class="modal__title">{{ title }}</h2>
    <p v-if="body" :id="bodyId" class="modal__body">{{ body }}</p>
    <slot />
    <p v-if="error" class="modal__error" role="alert">{{ error }}</p>
    <div class="modal__buttons">
      <slot name="actions" />
      <Button ref="cancelButton" :disabled="busy" @click="cancel">{{ t('action.cancel') }}</Button>
      <Button
        v-if="confirmLabel"
        ref="confirmButton"
        :variant="danger ? 'danger' : 'primary'"
        :disabled="busy"
        @click="emit('confirm')"
      >
        {{ confirmLabel }}
      </Button>
    </div>
  </dialog>
</template>

<style scoped>
.modal {
  inline-size: 420px;
  max-inline-size: calc(100% - 32px);
  padding: 20px;
  border: 1px solid var(--border-panel);
  border-radius: var(--r-12);
  background: var(--surface-panel);
  color: var(--text-primary);
  box-shadow: var(--shadow-card);
  font-size: 13px;
}

.modal::backdrop {
  background: var(--scrim);
}

.modal__title {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.modal__body,
.modal__error {
  margin-block: 8px 0;
  margin-inline: 0;
  overflow-wrap: anywhere;
}

.modal__body {
  color: var(--text-secondary);
}

.modal__error {
  color: var(--danger-text);
}

.modal__buttons {
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 8px;
  margin-block-start: 20px;
}
</style>
