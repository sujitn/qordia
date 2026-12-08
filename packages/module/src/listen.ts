import type { Listener } from '@finos/fdc3-standard';
import type { Connection, DeskEvent } from '@qordia/protocol';

/** Subscribes `handler` to the page's events; unsubscribing stops it, then calls `stopped`. */
export type Listen = (
  handler: (event: DeskEvent) => void,
  stopped?: () => void,
) => Promise<Listener>;

/**
 * Subscribes handlers to the page's events, and tells the runtime with `command`, and `args`
 * besides, that the module listens while any of them is subscribed.
 */
export function listening(
  connection: Connection,
  command: 'listen_choices' | 'listen_notifications' | 'listen_command' | 'listen_interceptor',
  args: Record<string, unknown> = {},
): Listen {
  let subscribed = 0;
  return async (handler, stopped = () => undefined) => {
    const watched = await connection.watch(handler);
    await connection.invoke(command, { ...args, listening: true }).catch(async (error: unknown) => {
      await watched.unsubscribe();
      throw error;
    });
    subscribed += 1;
    let done = false;
    return {
      unsubscribe: async () => {
        if (done) {
          return;
        }
        done = true;
        subscribed -= 1;
        try {
          if (subscribed === 0) {
            await connection.invoke(command, { ...args, listening: false });
          }
        } finally {
          await watched.unsubscribe();
          stopped();
        }
      },
    };
  };
}

/**
 * A `Listen` for each id, which tells the runtime with `command` that the module listens for the
 * id, given as `field`.
 */
export function listeningEach(
  connection: Connection,
  command: 'listen_command' | 'listen_interceptor',
  field: string,
): (id: string) => Listen {
  const listens = new Map<string, Listen>();
  return (id) => {
    let listen = listens.get(id);
    if (listen === undefined) {
      listen = listening(connection, command, { [field]: id });
      listens.set(id, listen);
    }
    return listen;
  };
}
