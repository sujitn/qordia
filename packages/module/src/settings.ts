import type { Listener } from '@finos/fdc3-standard';
import type { Connection, SettingChanged } from '@qordia/protocol';

/** A setting's value, of the type its module's manifest declares. */
export type SettingValue = SettingChanged['value'];

/** The settings the module's `qordia-module.json` declares, for the signed-in user. */
export interface Settings {
  /** The setting's value: the user's, else the desk's, else its default. */
  get<T extends SettingValue = SettingValue>(name: string): Promise<T>;
  /**
   * Gives the setting the user's `value`, which its manifest must allow, or with `null` takes it
   * back, so that the desk's applies again. The user's values follow them to other computers.
   */
  set(name: string, value: SettingValue | null): Promise<void>;
  /**
   * Calls `handler` with each value the setting takes from now on, as when the user sets it, here
   * or on another computer.
   */
  onChange(name: string, handler: (value: SettingValue) => void): Promise<Listener>;
}

/** The settings over `connection`. */
export function createSettings(connection: Connection): Settings {
  return {
    get: (name) => connection.invoke('get_setting', { setting: name }),
    set: (name, value) => connection.invoke('set_setting', { setting: name, value }),
    onChange: (name, handler) =>
      connection.watch((event) => {
        if (event.type === 'setting.changed' && event.setting === name) {
          handler(event.value);
        }
      }),
  };
}
