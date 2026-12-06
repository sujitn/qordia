import type { Context, Listener } from '@finos/fdc3-standard';
import type { ChoiceRequested, Connection } from '@qordia/protocol';

/**
 * A choice the user makes: which app or window should handle a raised intent. `requester` raised
 * it, with `context` if any, and the user may pick from `choices`, each once.
 */
export type ChoiceRequest = Pick<ChoiceRequested, 'requester' | 'choices'> & { context?: Context };

/** Asks the user the desk's intent choices. Needs `intents.resolve`. */
export interface IntentChoices {
  /**
   * Has `handler` ask the user each choice the desktop agent leaves to them, from now on. It
   * resolves with the index of the user's pick among the choices, or `null` when they cancel.
   * `cancelled` aborts once the choice no longer waits: the app that raised the intent went or
   * raised another, the user closed the module's window, or the listener was unsubscribed. Only
   * the first module granted `intents.resolve` is asked. A choice raised before any module is
   * asked waits ten seconds for one.
   */
  onChoose(
    handler: (request: ChoiceRequest, cancelled: AbortSignal) => Promise<number | null>,
  ): Promise<Listener>;
}

/** The intent choices over `connection`. */
export function createIntents(connection: Connection): IntentChoices {
  return {
    async onChoose(handler) {
      const waiting = new Map<number, AbortController>();
      const ask = async (id: number, request: ChoiceRequest): Promise<void> => {
        const cancelled = new AbortController();
        waiting.set(id, cancelled);
        const index = await handler(request, cancelled.signal).catch((error: unknown) => {
          console.error('Qordia: the intent resolver failed, so the choice is cancelled', error);
          return null;
        });
        waiting.delete(id);
        if (!cancelled.signal.aborted) {
          await connection.invoke('answer_choice', { id, index });
        }
      };
      const watched = await connection.watch((event) => {
        if (event.type === 'choice.requested') {
          const { id, requester, choices, context } = event;
          const request: ChoiceRequest =
            context === undefined
              ? { requester, choices }
              : { requester, choices, context: context as Context };
          ask(id, request).catch((error: unknown) => {
            console.error('Qordia: the intent resolver could not answer', error);
          });
        } else if (event.type === 'choice.cancelled') {
          waiting.get(event.id)?.abort();
        }
      });
      await connection
        .invoke('listen_choices', { listening: true })
        .catch(async (error: unknown) => {
          await watched.unsubscribe();
          throw error;
        });
      return {
        unsubscribe: async () => {
          await connection.invoke('listen_choices', { listening: false });
          await watched.unsubscribe();
          for (const cancelled of waiting.values()) {
            cancelled.abort();
          }
        },
      };
    },
  };
}
