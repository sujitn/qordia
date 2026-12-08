import { QordiaError } from './error';
import type {
  ChoiceCancelled,
  ChoiceRequested,
  CommandRun,
  InterceptionRequested,
  MonitorsChanged,
  SettingChanged,
  NotificationCreated,
  SessionEvent,
  StateEvent,
  WindowEvent,
  WorkspaceEvent,
} from './generated/index';

/** What the runtime tells pages. */
export type DeskEvent =
  | WindowEvent
  | SessionEvent
  | StateEvent
  | WorkspaceEvent
  | ChoiceRequested
  | ChoiceCancelled
  | NotificationCreated
  | CommandRun
  | SettingChanged
  | InterceptionRequested
  | MonitorsChanged;

/** The IPC that carries a page's calls, such as Tauri's. Calls reject with a `QordiaError`. */
export interface Ipc {
  /** Calls a command of the runtime. */
  invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>;
  /** A channel whose messages from the runtime reach `onMessage`, to pass to a command. */
  channel(onMessage: (message: unknown) => void): unknown;
}

/** A page's connection to the runtime. */
export interface Connection {
  /** Calls a command of the runtime. */
  invoke: Ipc['invoke'];
  /** Calls `handler` with every event the page may hear of, until it is unsubscribed. */
  watch(handler: (event: DeskEvent) => void): Promise<{ unsubscribe(): Promise<void> }>;
}

/** A connection over `ipc`. All its watchers share the one event channel the runtime gives a page. */
export function createConnection(ipc: Ipc): Connection {
  const watchers = new Set<{ handler: (event: DeskEvent) => void }>();
  let watching: Promise<void> | undefined;

  function receive(message: unknown): void {
    for (const { handler } of watchers) {
      try {
        handler(message as DeskEvent);
      } catch (error) {
        console.error('Qordia: an event handler failed', error);
      }
    }
  }

  return {
    invoke: (command, args) => ipc.invoke(command, args),
    async watch(handler) {
      const watcher = { handler };
      watchers.add(watcher);
      try {
        watching ??= ipc.invoke('watch_events', { channel: ipc.channel(receive) });
        await watching;
      } catch (error) {
        watching = undefined;
        watchers.delete(watcher);
        throw error;
      }
      return {
        unsubscribe: () => {
          watchers.delete(watcher);
          return Promise.resolve();
        },
      };
    },
  };
}

/**
 * Makes `connection` the page's. The runtime's preload does this, so apps bundle none of the
 * runtime's IPC.
 */
export function installConnection(connection: Connection): void {
  Object.defineProperty(globalThis, '__QORDIA__', { value: connection, configurable: true });
}

/** The page's connection. Calls reject with a `QordiaError`, `unavailable` outside a Qordia window. */
export const connection: Connection = {
  invoke: (command, args) => onPage((page) => page.invoke(command, args)),
  watch: (handler) => onPage((page) => page.watch(handler)),
};

/** Runs `call` on the page's connection. Its errors are of the preload's copy of `QordiaError`. */
async function onPage<T>(call: (page: Connection) => Promise<T>): Promise<T> {
  const { __QORDIA__: page } = globalThis as { __QORDIA__?: Connection };
  if (page === undefined) {
    const message = 'this page is not in a window of the Qordia runtime';
    throw new QordiaError({ code: 'unavailable', message });
  }
  try {
    return await call(page);
  } catch (error) {
    throw QordiaError.from(error);
  }
}
