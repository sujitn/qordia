import type { Listener } from '@finos/fdc3-standard';
import type { Connection, StateScope } from '@qordia/protocol';

export interface StateOptions {
  /**
   * Who shares the key: `app` by default. The others need the `state.shared` permission, and the
   * state of the `team` is read-only.
   */
  scope?: StateScope;
}

export interface SetOptions extends StateOptions {
  /**
   * Keeps the value on this computer, for as long as the key has one. Other state follows the user,
   * if the desk has a state service. A key that has a value already cannot become sensitive.
   */
  sensitive?: boolean;
}

/** What apps keep on the desk: any JSON, by key. */
export interface State {
  /** The value of `key`, or `null` without one. */
  get(key: string, options?: StateOptions): Promise<unknown>;
  set(key: string, value: unknown, options?: SetOptions): Promise<void>;
  delete(key: string, options?: StateOptions): Promise<void>;
  /**
   * Calls `handler` with the value of `key` now, and each time it changes, whoever changes it. The
   * value is `null` while the key has none.
   */
  subscribe(
    key: string,
    handler: (value: unknown) => void,
    options?: StateOptions,
  ): Promise<Listener>;
}

export function createState(connection: Connection): State {
  return {
    get: (key, { scope } = {}) => connection.invoke('get_state', { key, scope }),
    set: (key, value, { scope, sensitive } = {}) =>
      connection.invoke('set_state', { key, value, scope, sensitive }),
    delete: (key, { scope } = {}) => connection.invoke('delete_state', { key, scope }),
    subscribe: async (key, handler, { scope = 'app' } = {}) => {
      let changed = false as boolean;
      const listener = await connection.watch((event) => {
        if (event.type === 'state.changed' && event.key === key && event.scope === scope) {
          changed = true;
          handler(event.value ?? null);
        }
      });
      try {
        const value: unknown = await connection.invoke('get_state', { key, scope });
        if (!changed) {
          handler(value);
        }
      } catch (error) {
        await listener.unsubscribe();
        throw error;
      }
      return listener;
    },
  };
}
