import type { DesktopAgent, Listener } from '@finos/fdc3-standard';
import {
  type Auth,
  type Events,
  type Placement,
  type UserChannels,
  type Windows,
  type Workspaces,
  createPlatform,
} from '@qordia/platform';
import {
  type Connection,
  type DeskSnapshot,
  type ModuleInfo,
  type Monitor,
  type ReservedEdge,
  type SessionState,
  wholePosition,
  wholeSize,
} from '@qordia/protocol';

import { type Commands, type Dock, createCommands, createDock } from './commands';
import { type IntentChoices, createIntents } from './intents';
import { type Interceptors, createInterceptors } from './interceptors';
import { type ModuleNotifications, createModuleNotifications } from './notifications';
import { type Settings, createSettings } from './settings';

/**
 * What a module's code gets. Every call rejects with a `QordiaError`. One that needs a permission
 * the module lacks rejects with `permission_denied`, naming the permission and the file to add it
 * to.
 */
export interface ModuleContext {
  /**
   * The module: its id, version and title from its `qordia-module.json`, and the permissions the
   * desk granted it.
   */
  readonly module: ModuleInfo;
  /** The module's own `window.fdc3`. FDC3 knows the module by its id, as its `appId`. */
  readonly fdc3: DesktopAgent;
  /** The module's own window, which starts hidden. */
  readonly window: ThisWindow;
  /**
   * The desk's app windows. Opening one needs `apps.launch`, and controlling any app's needs
   * `windows.manage`.
   */
  readonly windows: Omit<Windows, 'current'>;
  /** What happens to the app windows the module may control. */
  readonly events: Events;
  /** The user's workspaces. Needs `workspaces.manage`. */
  readonly workspaces: Workspaces;
  /** The user's session. Signing out needs `auth.signOut`. */
  readonly auth: ModuleAuth;
  /** The choices the user makes when more than one app can handle an intent. */
  readonly intents: IntentChoices;
  /** Notifications for the user, and showing the desk's as its notification center. */
  readonly notifications: ModuleNotifications;
  /** The commands the desk's modules contribute: running any, and handling the module's own. */
  readonly commands: Commands;
  /** The buttons the desk's modules contribute for a dock. */
  readonly dock: Dock;
  /** Deciding whether each app's broadcast goes on. Needs `broadcasts.intercept`. */
  readonly interceptors: Interceptors;
  /** The settings the module declares, for the signed-in user. */
  readonly settings: Settings;
  /** Putting app windows on user channels, as a channel picker does. Needs `channels.manage`. */
  readonly channels: UserChannels;
  /** What the desk is doing, for a developer. Needs `desk.inspect`, on a desk started with `--dev`. */
  readonly inspector: Inspector;
}

/** The user's session. */
export interface ModuleAuth extends Pick<Auth, 'signOut' | 'onSessionChange'> {
  /** The session now, or `null` on a desk users do not sign in to. */
  getSession(): Promise<SessionState | null>;
}

/** What the desk is doing, for a developer. */
export interface Inspector {
  /**
   * The desk as it is now. Rejects with `permission_denied` on a desk not started with `--dev`,
   * and with `unauthenticated` while nobody is signed in.
   */
  snapshot(): Promise<DeskSnapshot>;
}

/** The module's own window. */
export interface ThisWindow {
  /** Shows the window, and with `focus` gives it the keyboard. */
  show(options?: { focus?: boolean }): Promise<void>;
  /** Hides the window. `window.close()`, and the user closing it, hide it too. */
  hide(): Promise<void>;
  /** Moves the window, resizes its content, or both, in logical pixels as `monitors` gives them. */
  setBounds(bounds: Placement): Promise<void>;
  /** The monitors, the primary one first, in the pixels `setBounds` takes now. */
  monitors(): Promise<Monitor[]>;
  /**
   * Puts the window where `where` says, given the monitors. It moves there first, then asks
   * `where` again: a move to a monitor of another scale changes the pixels the monitors are in.
   * Call it on the window, as `window.place(…)`: it uses the window's `monitors` and `setBounds`.
   */
  place(where: (monitors: Monitor[]) => Required<Placement> | undefined): Promise<void>;
  /**
   * Keeps a strip along `edge` of the primary monitor, `thickness` logical pixels deep (at most
   * 400), for the window while it shows, and puts the window there: other windows then maximise
   * beside it, as beside the taskbar. `null` gives the strip back, as the desk does once the page
   * goes. Resolves with whether the desk keeps strips at all, which only Windows does; elsewhere
   * place the window yourself. Needs `screen.reserve`.
   */
  reserveEdge(reserved: ReservedEdge | null): Promise<boolean>;
  /**
   * Calls `changed` each time what `monitors` answers changes and settles, within about a second,
   * on every system: a monitor comes or goes, the resolution, the taskbar, another app bar or a
   * strip a module keeps changes, or a bar moves to another edge. Not for the monitors as the
   * module starts, so place the window then too. Call `place` again from `changed`; a promise it
   * returns that rejects is logged.
   */
  onMonitorsChange(changed: () => void | Promise<void>): Promise<Listener>;
}

/** The context of the module `module`, whose page has `connection` and `fdc3`. */
export function createContext(
  module: ModuleInfo,
  connection: Connection,
  fdc3: DesktopAgent,
): ModuleContext {
  const { windows, events, workspaces, auth, notifications, channels } = createPlatform(connection);
  return {
    module,
    fdc3,
    window: {
      show: ({ focus = false } = {}) => connection.invoke('show_window', { shown: true, focus }),
      hide: () => connection.invoke('show_window', { shown: false }),
      async setBounds({ position, size }) {
        if (position) {
          await connection.invoke('move_window', { position: wholePosition(position) });
        }
        if (size) {
          await connection.invoke('resize_window', { size: wholeSize(size) });
        }
      },
      monitors: () => connection.invoke('list_monitors'),
      reserveEdge: (reserved) => connection.invoke('reserve_edge', { reserved }),
      onMonitorsChange: (changed) =>
        connection.watch((event) => {
          if (event.type === 'monitors.changed') {
            Promise.resolve(changed()).catch((error: unknown) => {
              console.error('Qordia: a monitors change handler failed', error);
            });
          }
        }),
      async place(where) {
        const moving = where(await this.monitors());
        if (moving === undefined) {
          return;
        }
        await this.setBounds({ position: moving.position });
        const there = where(await this.monitors());
        if (there !== undefined) {
          await this.setBounds(there);
        }
      },
    },
    windows,
    events,
    workspaces,
    auth: { ...auth, getSession: () => connection.invoke('get_session') },
    intents: createIntents(connection),
    notifications: createModuleNotifications(connection, notifications),
    commands: createCommands(connection),
    dock: createDock(connection),
    interceptors: createInterceptors(connection),
    settings: createSettings(connection),
    channels,
    inspector: { snapshot: () => connection.invoke('inspect_desk') },
  };
}
