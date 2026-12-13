import { onBeforeUnmount, onMounted, shallowRef, watch, type ShallowRef } from 'vue';
import { invokeCommand } from '../../ipc/commands';
import { reportError, toGlintError } from '../../ipc/errors';
import type { SettingsPatchView, ShortcutName, ToolShortcutName } from '../../ipc/types';
import { useEvent } from '../../ipc/use-event';
import { useSettingsStore } from '../../stores/settings';
import {
  recorderStep,
  type RecorderEffect,
  type RecorderEvent,
  type RecorderState,
} from './recorder';

export type RecordedRow =
  { kind: 'shortcut'; id: ShortcutName } | { kind: 'tool'; id: ToolShortcutName };
type Commit = Extract<RecorderEffect, { kind: 'commit' }>;

const IDLE: RecorderState = { kind: 'idle' };

function patchOf(row: RecordedRow, { accelerator, acceptReserved }: Commit): SettingsPatchView {
  return row.kind === 'shortcut'
    ? { op: 'setShortcut', value: { id: row.id, accelerator, acceptReserved } }
    : { op: 'setToolKey', value: { tool: row.id, key: accelerator ?? '' } };
}

export interface Recorder {
  state: Readonly<ShallowRef<RecorderState>>;
  stateOf: (row: RecordedRow) => RecorderState;
  start: (row: RecordedRow) => void;
  stop: () => void;
  cancel: () => void;
  useAnyway: () => void;
}

export function useRecorder(): Recorder {
  const store = useSettingsStore();
  const row = shallowRef<RecordedRow | null>(null);
  const state = shallowRef<RecorderState>(IDLE);
  let announced: Promise<void> = Promise.resolve();

  function dispatch(event: RecorderEvent): void {
    if (!row.value) return;
    const { state: next, effect } = recorderStep(state.value, event, row.value.kind);
    state.value = next;
    if (effect.kind === 'commit') {
      void store
        .apply(patchOf(row.value, effect))
        .then((error) => dispatch({ kind: 'result', error }));
    }
  }

  const cancel = (): void => dispatch({ kind: 'cancel' });

  function stop(): void {
    if (state.value.kind === 'recording') cancel();
  }

  function start(next: RecordedRow): void {
    if (state.value.kind === 'saving') return;
    cancel();
    row.value = next;
    dispatch({ kind: 'start' });
  }

  function announce(active: boolean): void {
    announced = announced
      .then(() => invokeCommand('shortcut_recording', { active }))
      .then(
        () => undefined,
        (error: unknown) => {
          reportError('settings', toGlintError(error));
          if (active) stop();
        },
      );
  }

  function onKey(event: KeyboardEvent): void {
    if (state.value.kind === 'recording') {
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) dispatch({ kind: 'key', event, down: event.type === 'keydown' });
    } else if (event.type === 'keydown' && event.key === 'Escape') {
      cancel();
    }
  }

  watch(() => state.value.kind === 'recording', announce, { flush: 'sync' });
  useEvent('settings', 'shortcut:pressed', ({ id }) => {
    if (row.value?.kind === 'shortcut' && row.value.id === id) stop();
    else dispatch({ kind: 'pressed', id });
  });
  onMounted(() => {
    window.addEventListener('keydown', onKey, true);
    window.addEventListener('keyup', onKey, true);
    window.addEventListener('blur', stop);
  });
  onBeforeUnmount(() => {
    window.removeEventListener('keydown', onKey, true);
    window.removeEventListener('keyup', onKey, true);
    window.removeEventListener('blur', stop);
    stop();
  });

  return {
    state,
    stateOf: ({ kind, id }) =>
      row.value?.kind === kind && row.value.id === id ? state.value : IDLE,
    start,
    stop,
    cancel,
    useAnyway: () => dispatch({ kind: 'use-anyway' }),
  };
}
