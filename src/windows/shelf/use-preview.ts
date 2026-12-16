import { onScopeDispose, shallowRef, watch, type Ref } from 'vue';
import { invokeCommand } from '../../ipc/commands';
import type { CommandErrorView, ShelfFrameView, ShelfPreview } from '../../ipc/types';
import { useEvent } from '../../ipc/use-event';

export type PictureLoad = 'waiting' | 'loading' | 'shown' | 'failed';

export interface PreviewHost {
  framed(frame: ShelfFrameView): void;
  failure(error: unknown): CommandErrorView;
  notFramed(): void;
  notRead(id: number, refusal: CommandErrorView): void;
}

const REST_MS = 100;

export function usePreview(selectedId: Readonly<Ref<number | null>>, host: PreviewHost) {
  const isOpen = shallowRef(false);
  const content = shallowRef<ShelfPreview | null>(null);
  const picture = shallowRef<PictureLoad>('waiting');

  let asked: object | null = null;
  let changedAt = -Infinity;
  let restTimer = 0;

  let session = 0;
  let isLarge = false;
  let isFraming = false;

  function forget(): void {
    window.clearTimeout(restTimer);
    asked = null;
    content.value = null;
    picture.value = 'waiting';
  }

  async function ask(id: number): Promise<void> {
    const turn = {};
    asked = turn;
    try {
      const answer = await invokeCommand('shelf_preview', { id });
      if (asked === turn) content.value = answer;
    } catch (e) {
      const refusal = host.failure(e);
      if (asked === turn) host.notRead(id, refusal);
    }
  }

  function read(id: number): void {
    picture.value = 'loading';
    void ask(id);
  }

  function change(id: number): void {
    forget();
    const now = performance.now();
    const isSingleStep = now - changedAt >= REST_MS;
    changedAt = now;
    if (isSingleStep) read(id);
    else restTimer = window.setTimeout(() => read(id), REST_MS);
  }

  async function fitWindow(): Promise<void> {
    if (isFraming) return;
    const current = session;
    isFraming = true;
    while (current === session && isLarge !== isOpen.value) {
      const open = isOpen.value;
      try {
        const frame = await invokeCommand('shelf_preview_frame', { open });
        if (current !== session) return;
        isLarge = open;
        host.framed(frame);
      } catch (e) {
        host.failure(e);
        if (current !== session) return;
        isLarge = false;
        if (open) {
          close();
          host.notFramed();
        }
      }
    }
    if (current === session) isFraming = false;
  }

  function open(): void {
    const id = selectedId.value;
    if (id === null) return;
    isOpen.value = true;
    changedAt = -Infinity;
    void fitWindow();
    read(id);
  }

  function close(): void {
    if (!isOpen.value) return;
    isOpen.value = false;
    forget();
    void fitWindow();
  }

  function drop(): void {
    session += 1;
    isLarge = false;
    isFraming = false;
    isOpen.value = false;
    forget();
  }

  function settlePicture(state: 'shown' | 'failed'): void {
    if (picture.value === 'loading') picture.value = state;
  }

  watch(
    selectedId,
    (id) => {
      if (!isOpen.value) return;
      if (id === null) close();
      else change(id);
    },
    { flush: 'sync' },
  );
  onScopeDispose(drop);

  const listening = useEvent('shelf', 'history:text', ({ id }) => {
    if (asked !== null && id === selectedId.value) void ask(id);
  });

  return {
    isOpen,
    content,
    picture,
    listening,
    toggle: () => (isOpen.value ? close() : open()),
    close,
    drop,
    settlePicture,
  };
}
