import type { Listener } from '@finos/fdc3-standard';
import type { WindowEvent } from '@qordia/protocol';

/** What happens on the desk. */
export interface Events {
  /**
   * Calls `handler` with every event of `type`, such as `app.launched`, about this app's
   * windows. With the `windows.manage` permission, about every app's.
   */
  on(type: WindowEvent['type'], handler: (event: WindowEvent) => void): Promise<Listener>;
}
