<script setup lang="ts">
import { computed, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Icon from '../../../components/Icon.vue';
import { formatShortcut, type ShortcutKey } from '../../../i18n/shortcuts';
import type { ShelfItem } from '../../../ipc/types';
import { usePlatform } from '../../platform';
import type { Orientation, ShelfAction } from '../keys';
import { isPicture } from '../preview-facts';

const props = defineProps<{
  item: ShelfItem | null;
  error: string | null;
  orientation: Orientation;
  overlay: boolean;
  queued: number | null;
  preview?: boolean;
  sectionName?: string | null;
}>();

const emit = defineEmits<{ press: [action: ShelfAction] }>();

interface ActionButton {
  action: ShelfAction;
  keys: readonly ShortcutKey[];
  labelKey: string;
  isOff: boolean;
  isExtra?: boolean;
  name?: string | null;
}

const COPY_TEXT: ShelfAction = { kind: 'copyText' };
const EDIT: ShelfAction = { kind: 'edit' };
const ASSIGN: ShelfAction = { kind: 'assign' };
const QUEUE: ShelfAction = { kind: 'queue' };

const { t } = useI18n();
const platform = usePlatform();
const buttons = useTemplateRef<HTMLButtonElement[]>('buttons');

const contentActions = computed<readonly ActionButton[]>(() => {
  const { item, preview } = props;
  if (!item) return [];
  const editKeys: readonly ShortcutKey[] = preview ? ['E'] : ['mod', 'E'];
  return [
    ...(preview && item.plain
      ? [
          {
            action: COPY_TEXT,
            keys: ['mod', 'C'],
            labelKey: 'action.ocrCopy',
            isOff: false,
          } as const,
        ]
      : []),
    ...(isPicture(item)
      ? [{ action: EDIT, keys: editKeys, labelKey: 'shelf.preview.edit', isOff: false }]
      : []),
  ];
});

const sectionActions = computed<readonly ActionButton[]>(() => {
  if (props.preview) return [];
  const name = props.sectionName ?? null;
  const labelKey = name === null ? 'shelf.section.choose' : 'shelf.section.current';
  return [{ action: ASSIGN, keys: ['mod', 'S'], labelKey, name, isOff: props.item === null }];
});

const actions = computed<readonly ActionButton[]>(() => {
  const { item } = props;
  const isOff = item === null;
  const pin = item?.pinned ? { labelKey: 'shelf.unpin' } : { labelKey: 'action.pin' };
  const queue = props.queued === null ? 'shelf.queue.add' : 'shelf.queue.remove';
  return [
    { action: { kind: 'paste', plain: false }, keys: ['enter'], labelKey: 'shelf.paste', isOff },
    {
      action: { kind: 'paste', plain: true },
      keys: ['shift', 'enter'],
      labelKey: 'shelf.pastePlain',
      isOff: !item?.plain,
      isExtra: true,
    },
    ...contentActions.value,
    { action: { kind: 'pin' }, keys: ['mod', 'P'], ...pin, isOff },
    ...sectionActions.value,
    { action: QUEUE, keys: ['mod', 'K'], labelKey: queue, isOff },
    { action: { kind: 'delete' }, keys: ['mod', 'backspace'], labelKey: 'action.delete', isOff },
    {
      action: { kind: props.preview ? 'preview' : 'close' },
      keys: ['esc'],
      labelKey: 'action.close',
      isOff: false,
      isExtra: true,
    },
  ];
});

function press({ action, isOff }: ActionButton): void {
  if (!isOff) emit('press', action);
}

function walk(event: KeyboardEvent): void {
  if (props.preview) return;
  const by = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
  if (by === undefined || event.altKey || event.metaKey || event.ctrlKey) return;
  event.preventDefault();
  event.stopPropagation();
  const all = buttons.value ?? [];
  const at = all.findIndex((button) => button === document.activeElement);
  for (let next = at + by; next >= 0 && next < all.length; next += by) {
    all[next]?.focus();
    if (document.activeElement === all[next]) return;
  }
}
</script>

<template>
  <div
    class="actions"
    :class="[`actions--${orientation}`, { 'actions--overlay': overlay }]"
    data-region
    @keydown="walk"
  >
    <p v-if="error" class="actions__error" role="alert">
      <Icon name="warning" :size="14" />{{ error }}
    </p>
    <template v-else>
      <button
        v-for="button in actions"
        ref="buttons"
        :key="button.keys.join()"
        type="button"
        tabindex="0"
        class="actions__button"
        :class="{ 'actions__button--extra': button.isExtra }"
        :aria-disabled="button.isOff || undefined"
        :aria-haspopup="button.action === ASSIGN ? 'menu' : undefined"
        :aria-label="button.name ? t(button.labelKey, { name: button.name }) : undefined"
        :title="button.name ?? undefined"
        @mousedown.prevent
        @click="press(button)"
      >
        <span class="actions__key" aria-hidden="true">{{
          formatShortcut(button.keys, platform)
        }}</span>
        <span class="actions__label">{{ button.name ?? t(button.labelKey) }}</span>
      </button>
    </template>
  </div>
</template>

<style scoped>
.actions {
  display: flex;
  flex: none;
  min-block-size: var(--hit-36);
  font-size: 12px;
}

.actions--horizontal {
  gap: 4px;
  padding-inline: 8px;
}

.actions--vertical {
  flex-wrap: wrap;
  margin-inline: -8px;
}

.actions--overlay {
  position: absolute;
  inset-block-end: 0;
  inset-inline: 0;
  background: var(--surface-panel);
}

.actions__button {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 6px;
  max-inline-size: 100%;
  min-block-size: var(--hit-36);
  padding-block: 0;
  padding-inline: 8px;
  border: 0;
  border-radius: var(--r-8);
  background: transparent;
  text-align: start;
  cursor: pointer;
}

.actions--horizontal .actions__button {
  white-space: nowrap;
}

.actions--horizontal .actions__button:not([title]) {
  flex-shrink: 1;
  min-inline-size: 0;
}

.actions__key {
  flex: none;
  font-weight: 600;
}

.actions__label {
  color: var(--text-muted);
}

.actions--horizontal .actions__label,
.actions__button[title] .actions__label {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.actions__button[title] .actions__label {
  max-inline-size: 160px;
}

.actions__button:hover {
  background: var(--surface-selected);
}

.actions__button:hover .actions__label {
  color: var(--text-secondary);
}

.actions__button:focus-visible {
  outline-offset: -2px;
}

.actions__button[aria-disabled='true'] {
  background: transparent;
  cursor: default;
}

.actions__button[aria-disabled='true'] :is(.actions__key, .actions__label) {
  color: var(--text-disabled);
}

.actions__error {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  padding-inline: 8px;
  color: var(--danger-text);
}

@container shelf (inline-size < 1100px) {
  .actions--horizontal .actions__button--extra {
    display: none;
  }
}
</style>
