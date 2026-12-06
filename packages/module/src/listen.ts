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
  command: 'listen_choices' | 'listen_notifications' | 'listen_command',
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
