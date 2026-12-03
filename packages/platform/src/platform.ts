import type { App, Connection } from '@qordia/protocol';

import type { Events } from './events';
import { type Windows, createWindows } from './windows';

/** The app this page belongs to. */
export interface ThisApp {
  /** The app's entry in the desk's manifest. */
  getManifest(): Promise<App>;
}

/** What Qordia adds to FDC3. Every call rejects with a `QordiaError`. */
export interface Platform {
  windows: Windows;
  events: Events;
  app: ThisApp;
}

/** The platform over `connection`, for tests. Apps use their page's, which this package exports. */
export function createPlatform(connection: Connection): Platform {
  return {
    windows: createWindows(connection),
    events: {
      on: (type, handler) =>
        connection.watch((event) => {
          if (event.type === type) {
            handler(event);
          }
        }),
    },
    app: { getManifest: () => connection.invoke('get_manifest') },
  };
}
