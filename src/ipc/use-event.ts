import { onScopeDispose } from 'vue';
import { reportError, toGlintError } from './errors';
import { onEvent } from './events';
import type { EventName, EventPayload, FrontendContext } from './types';

export function useEvent<E extends EventName>(
  where: FrontendContext,
  name: E,
  handler: (payload: EventPayload[E]) => void,
): Promise<void> {
  const report = (error: unknown): void => reportError(where, toGlintError(error));
  const subscription = onEvent(name, handler).catch((error: unknown) => {
    report(error);
    return null;
  });
  onScopeDispose(() => void subscription.then((unlisten) => unlisten?.()).catch(report));
  return subscription.then(() => undefined);
}
