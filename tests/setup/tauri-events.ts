import type { EventTarget as TauriEventTarget } from '@tauri-apps/api/event';
import { mockIPC, mockWindows } from '@tauri-apps/api/mocks';
import type { EventName } from '../../src/ipc/types';

interface Listener {
  event: string;
  target: TauriEventTarget;
  handler: number;
}

type CommandHandler = (cmd: string, args: Record<string, unknown>) => unknown;

declare global {
  interface Window {
    __TAURI_INTERNALS__: { runCallback(id: number, data: unknown): void };
  }
}

export function routeTauriEvents(
  windowLabel: string,
  onCommand: CommandHandler = () => null,
  hostReady?: Promise<void>,
) {
  const listeners = new Map<number, Listener>();

  mockWindows(windowLabel);
  mockIPC((cmd, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    if (cmd === 'plugin:event|listen') {
      const listener = args as unknown as Listener;
      const register = (): number => {
        listeners.set(listener.handler, listener);
        return listener.handler;
      };
      return hostReady ? hostReady.then(register) : register();
    }
    if (cmd === 'plugin:event|unlisten') {
      listeners.delete(args.eventId as number);
      return null;
    }
    return onCommand(cmd, args);
  });

  function deliver(
    event: EventName,
    payload: unknown,
    accepts: (target: TauriEventTarget) => boolean,
  ): void {
    for (const listener of [...listeners.values()]) {
      if (listener.event !== event || !accepts(listener.target)) continue;
      window.__TAURI_INTERNALS__.runCallback(listener.handler, {
        event,
        payload,
        id: listener.handler,
      });
    }
  }

  return {
    emitTo: (label: string, event: EventName, payload: unknown): void =>
      deliver(
        event,
        payload,
        (target) => target.kind === 'Any' || ('label' in target && target.label === label),
      ),
    broadcast: (event: EventName, payload: unknown): void => deliver(event, payload, () => true),
    listening: (event: EventName): boolean =>
      [...listeners.values()].some((listener) => listener.event === event),
  };
}
