import type { AppIdentifier, Context, ContextMetadata, Listener } from '@finos/fdc3-standard';
import type { Connection, InterceptionRequested } from '@qordia/protocol';

import { listeningEach } from './listen';

/** An app's broadcast, which the desk holds until the module's interceptor answers. */
export interface Broadcast {
  /** The app instance that sent it. */
  source: AppIdentifier;
  /** The channel it is for. */
  channelId: string;
  context: Context;
  /** Its FDC3 context metadata, as the apps that get it will see it. */
  metadata: ContextMetadata;
}

/** Whether a broadcast goes on: `block` stops it, for a reason the desk logs. */
export type Verdict = { action: 'pass' } | { action: 'block'; reason: string };

/** Sees each app's broadcast before it is delivered. Needs `broadcasts.intercept`. */
export interface Interceptors {
  /**
   * Has `handler` decide about each app's broadcast as the module's interceptor `id`, from now
   * on. A blocked broadcast reaches no app, and the app that sent it gets `AccessDenied`. A
   * handler that throws lets the broadcast through, as does one that takes more than a second;
   * after three of those in a row, the interceptor is no longer asked until the module handles it
   * again, as its page does when it loads again. A module handles only the interceptors its
   * `qordia-module.json` contributes, and when it handles one more than once, the first answer
   * counts.
   */
  handle(
    id: string,
    handler: (broadcast: Broadcast) => Verdict | Promise<Verdict>,
  ): Promise<Listener>;
}

/** The interceptors over `connection`. */
export function createInterceptors(connection: Connection): Interceptors {
  const listen = listeningEach(connection, 'listen_interceptor', 'interceptor');
  return {
    handle(id, handler) {
      return listen(id)((event) => {
        if (event.type !== 'interception.requested' || event.interceptor !== id) {
          return;
        }
        decide(event, handler)
          .then((block) => connection.invoke('answer_interceptor', { id: event.id, block }))
          .catch((error: unknown) => {
            console.error(`Qordia: the interceptor ${id} could not answer`, error);
          });
      });
    },
  };
}

/** What `handler` decides about the broadcast `asked`: the reason to block it, or `null`. */
async function decide(
  asked: InterceptionRequested,
  handler: (broadcast: Broadcast) => Verdict | Promise<Verdict>,
): Promise<string | null> {
  const metadata = asked.metadata as unknown as ContextMetadata;
  const broadcast: Broadcast = {
    source: metadata.source,
    channelId: asked.channelId,
    context: asked.context as Context,
    metadata,
  };
  try {
    const verdict = await handler(broadcast);
    if (verdict.action !== 'block') {
      return null;
    }
    // Code without the types may leave the reason out, and it blocks all the same.
    const reason: unknown = verdict.reason;
    return typeof reason === 'string' ? reason : '';
  } catch (error) {
    console.error(
      `Qordia: the interceptor ${asked.interceptor} failed, so the broadcast goes on`,
      error,
    );
    return null;
  }
}
