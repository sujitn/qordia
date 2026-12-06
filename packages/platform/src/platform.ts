import type { Connection } from '@qordia/protocol';

import { type ThisApp, createApp } from './app';
import { type Auth, createAuth } from './auth';
import { type UserChannels, createChannels } from './channels';
import type { Events } from './events';
import { type Notifications, createNotifications } from './notifications';
import { type State, createState } from './state';
import { type Windows, createWindows } from './windows';
import { type Workspaces, createWorkspaces } from './workspaces';

/** What Qordia adds to FDC3. Every call rejects with a `QordiaError`. */
export interface Platform {
  windows: Windows;
  events: Events;
  app: ThisApp;
  auth: Auth;
  state: State;
  workspaces: Workspaces;
  notifications: Notifications;
  channels: UserChannels;
}

/** The platform over `connection`, for tests. Apps use their page's, which this package exports. */
export function createPlatform(connection: Connection): Platform {
  return {
    windows: createWindows(connection),
    events: {
      on: (type, handler) =>
        connection.watch((event) => {
          if ('window' in event && event.type === type) {
            handler(event);
          }
        }),
    },
    app: createApp(connection),
    auth: createAuth(connection),
    state: createState(connection),
    workspaces: createWorkspaces(connection),
    notifications: createNotifications(connection),
    channels: createChannels(connection),
  };
}
