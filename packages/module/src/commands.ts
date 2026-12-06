import type { Listener } from '@finos/fdc3-standard';
import type { CommandInfo, Connection, DockItemInfo } from '@qordia/protocol';

import { type Listen, listening } from './listen';

/** The commands the desk's modules contribute, which people run from a dock or a launcher. */
export interface Commands {
  /**
   * Runs `handler` each time someone runs the module's command `id`, from now on. A module
   * handles only the commands its `qordia-module.json` contributes.
   */
  handle(id: string, handler: () => void | Promise<void>): Promise<Listener>;
  /**
   * Runs any module's command `id`. It resolves once the command's module is told, and rejects
   * when that module does not handle it now.
   */
  execute(id: string): Promise<void>;
  /** Every module's commands, in the desk's order. */
  list(): Promise<CommandInfo[]>;
}

/** The buttons the desk's modules contribute for a dock. */
export interface Dock {
  /** The dock items, in the order to show them. Each runs its command with `commands.execute`. */
  items(): Promise<DockItemInfo[]>;
}

/** The commands over `connection`. */
export function createCommands(connection: Connection): Commands {
  const listens = new Map<string, Listen>();
  return {
    handle(id, handler) {
      let listen = listens.get(id);
      if (listen === undefined) {
        listen = listening(connection, 'listen_command', { command: id });
        listens.set(id, listen);
      }
      return listen((event) => {
        if (event.type === 'command.run' && event.command === id) {
          Promise.resolve()
            .then(handler)
            .catch((error: unknown) => {
              console.error(`Qordia: the command ${id} failed`, error);
            });
        }
      });
    },
    execute: (id) => connection.invoke('run_command', { command: id }),
    list: () => connection.invoke('list_commands'),
  };
}

/** The dock items over `connection`. */
export function createDock(connection: Connection): Dock {
  return { items: () => connection.invoke('list_dock_items') };
}
