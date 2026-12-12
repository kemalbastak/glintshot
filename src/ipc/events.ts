import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import { eventGuards, type Guard } from './guards';
import type { EventName, EventPayload } from './types';

export function onEvent<E extends EventName>(
  name: E,
  handler: (payload: EventPayload[E]) => void,
): Promise<() => void> {
  const guard: Guard<EventPayload[E]> = eventGuards[name];
  return getCurrentWebviewWindow().listen<unknown>(name, (event) => {
    if (guard(event.payload)) handler(event.payload);
    else console.error(`glintshot: dropped invalid ${name} payload`);
  });
}
