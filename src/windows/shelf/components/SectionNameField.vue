<script setup lang="ts">
import { onMounted, shallowRef, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Icon from '../../../components/Icon.vue';
import { isComposed } from '../keys';
import PlacedPopover from './PlacedPopover.vue';

const props = defineProps<{ anchor: Element | null; name: string; error: string | null }>();

const emit = defineEmits<{ save: [name: string]; dismiss: []; lost: [] }>();

const { t } = useI18n();
const field = useTemplateRef<HTMLInputElement>('field');
const text = shallowRef(props.name);

function keyDown(event: KeyboardEvent): void {
  if (isComposed(event)) return;
  if (event.key !== 'Enter' && event.key !== 'Tab') return;
  event.preventDefault();
  if (event.key === 'Tab') emit('dismiss');
  else if (!event.repeat) emit('save', text.value);
}

onMounted(() => {
  field.value?.focus();
  field.value?.select();
});
</script>

<template>
  <PlacedPopover :anchor="anchor" @dismiss="$emit('dismiss')" @lost="$emit('lost')">
    <input
      ref="field"
      v-model="text"
      class="name"
      type="text"
      :aria-label="t('shelf.section.name')"
      :placeholder="t('shelf.section.name')"
      :aria-invalid="error !== null"
      :aria-describedby="error === null ? undefined : 'shelf-section-error'"
      autocomplete="off"
      autocorrect="off"
      autocapitalize="off"
      spellcheck="false"
      @keydown="keyDown"
    />
    <p v-if="error" id="shelf-section-error" class="name__error" role="alert">
      <Icon name="warning" :size="14" />{{ error }}
    </p>
  </PlacedPopover>
</template>

<style scoped>
.name {
  inline-size: 220px;
  max-inline-size: 100%;
  block-size: var(--hit-36);
  padding-block: 0;
  padding-inline: 10px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-6);
  background: var(--surface-panel);
  font-size: 13px;
}

.name:focus {
  border-color: var(--color-accent);
  outline: 1px solid var(--color-accent);
}

.name[aria-invalid='true'] {
  border-color: var(--danger-text);
}

.name::placeholder {
  color: var(--text-muted);
}

.name__error {
  display: flex;
  align-items: center;
  gap: 6px;
  max-inline-size: 220px;
  margin: 0;
  padding: 6px 6px 4px;
  color: var(--danger-text);
  font-size: 12px;
}
</style>
