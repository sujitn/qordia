import type { Listener } from '@finos/fdc3-standard';
import type { App, Connection } from '@qordia/protocol';

/** The app this page belongs to. */
export interface ThisApp {
  /** The app's entry in the desk's manifest. */
  getManifest(): Promise<App>;
  /**
   * Calls `handler` each time the desk is saved, and keeps the JSON it returns for this window. It
   * has half a second.
   */
  onSaveState(handler: () => unknown): Promise<Listener>;
  /** What this window kept when it was last saved, or `null` if it is new. */
  getSavedState(): Promise<unknown>;
}

export function createApp(connection: Connection): ThisApp {
  return {
    getManifest: () => connection.invoke('get_manifest'),
    onSaveState: (handler) => {
      const save = async (): Promise<void> => {
        await connection.invoke('save_app_state', { state: (await handler()) ?? null });
      };
      return connection.watch((event) => {
        if (event.type === 'workspace.saving') {
          save().catch((error: unknown) => {
            console.error("Qordia: cannot save this window's state", error);
          });
        }
      });
    },
    getSavedState: () => connection.invoke('get_saved_state'),
  };
}
