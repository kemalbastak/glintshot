import { onScopeDispose } from 'vue';
import { reportError, toGlintError } from './errors';
import { onEvent } from './events';
import type { EventName, EventPayload, FrontendContext } from './types';

export function useEvent<E extends EventName>(
  where: FrontendContext,
  name: E,
  handler: (payload: EventPayload[E]) => void,
): void {
  const subscription = onEvent(name, handler);
  const report = (error: unknown): void => reportError(where, toGlintError(error));
  subscription.catch(report);
  onScopeDispose(() => void subscription.then((unlisten) => unlisten()).catch(report));
}
