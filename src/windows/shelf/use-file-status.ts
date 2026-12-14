import { shallowRef } from 'vue';
import { invokeCommand } from '../../ipc/commands';
import type { ShelfFileStatus } from '../../ipc/types';

const MAX_IDS = 50;

export function useFileStatus(failed: (error: unknown) => void) {
  const statuses = shallowRef<ReadonlyMap<number, ShelfFileStatus>>(new Map());
  const asked = new Set<number>();
  let wanted: readonly number[] = [];
  let isRunning = false;
  let session = 0;

  const unasked = (): number[] => wanted.filter((id) => !asked.has(id)).slice(0, MAX_IDS);

  async function ask(ids: number[]): Promise<void> {
    const current = session;
    for (const id of ids) asked.add(id);
    try {
      const found = await invokeCommand('shelf_file_status', { ids });
      if (current !== session) return;
      const added = found.map((status) => [status.id, status] as const);
      statuses.value = new Map([...statuses.value, ...added]);
    } catch (error) {
      failed(error);
    }
  }

  async function show(ids: readonly number[]): Promise<void> {
    wanted = ids;
    if (isRunning) return;
    isRunning = true;
    for (let next = unasked(); next.length > 0; next = unasked()) await ask(next);
    isRunning = false;
  }

  function clear(): void {
    session += 1;
    wanted = [];
    asked.clear();
    statuses.value = new Map();
  }

  return { statuses, show, clear };
}
