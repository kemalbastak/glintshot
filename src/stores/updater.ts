import { defineStore } from 'pinia';
import { shallowRef } from 'vue';
import { invokeCommand } from '../ipc/commands';
import { shownError } from '../ipc/errors';
import type { CommandErrorView, ErrorCode, UpdaterView } from '../ipc/types';

const USER_OUTCOMES: ReadonlySet<ErrorCode> = new Set([
  'updater-busy',
  'updater-unconfigured',
  'invalid-input',
]);

export const useUpdaterStore = defineStore('updater', () => {
  const view = shallowRef<UpdaterView | null>(null);
  const error = shallowRef<CommandErrorView | null>(null);
  let latest = 0;
  let isActing = false;

  function follow(changed: UpdaterView): void {
    latest += 1;
    view.value = changed;
    error.value = null;
  }

  async function ask(request: () => Promise<UpdaterView | null>): Promise<void> {
    latest += 1;
    const asked = latest;
    error.value = null;
    try {
      const answer = await request();
      if (answer && asked === latest) view.value = answer;
    } catch (e) {
      error.value = shownError('settings', e, USER_OUTCOMES);
    }
  }

  async function act(request: () => Promise<UpdaterView | null>): Promise<void> {
    if (isActing) return;
    isActing = true;
    await ask(request);
    isActing = false;
  }

  return {
    view,
    error,
    follow,
    load: () => ask(() => invokeCommand('updater_state', {})),
    check: () => act(() => invokeCommand('updater_check', {})),
    download: () => act(() => invokeCommand('updater_download', {})),
    install: () => act(() => invokeCommand('updater_install', {})),
  };
});
