import type { AppMetadata, Listener } from '@finos/fdc3-standard';
import {
  type Connection,
  type Position,
  type Size,
  type WindowEvent,
  type WindowInfo,
  wholePosition,
  wholeSize,
} from '@qordia/protocol';

/** Where a window goes. The desk's manifest and the window system fill in what is left out. */
export interface Placement {
  position?: Position;
  size?: Size;
}

/**
 * The desk's app windows. An app controls its own, and with the `windows.manage` permission
 * every app's. `close`, `move`, `resize` and `focus` resolve once the window system has been
 * asked; an event tells when it has happened.
 */
export interface Windows {
  /**
   * The desk's apps, in its manifest's order, as FDC3 describes them: id, title, icons and the
   * rest. Needs the `apps.launch` permission.
   */
  apps(): Promise<AppMetadata[]>;
  /** Opens a window of `appId`. Needs the `apps.launch` permission. */
  open(appId: string, placement?: Placement): Promise<WindowInfo>;
  close(instanceId: string): Promise<void>;
  move(instanceId: string, position: Position): Promise<void>;
  resize(instanceId: string, size: Size): Promise<void>;
  /** Brings a window to the front, with the keyboard. */
  focus(instanceId: string): Promise<void>;
  /** The window this page is in. */
  current(): Promise<WindowInfo>;
  /** The open windows this app controls. */
  list(): Promise<WindowInfo[]>;
  /** Calls `handler` with everything that happens to a window this app controls. */
  onEvent(instanceId: string, handler: (event: WindowEvent) => void): Promise<Listener>;
}

export function createWindows(connection: Connection): Windows {
  return {
    apps: () => connection.invoke('list_apps'),
    open: (appId, { position, size } = {}) =>
      connection.invoke('launch_app', {
        appId,
        position: position && wholePosition(position),
        size: size && wholeSize(size),
      }),
    close: (instanceId) => connection.invoke('close_window', { instanceId }),
    move: (instanceId, position) =>
      connection.invoke('move_window', { instanceId, position: wholePosition(position) }),
    resize: (instanceId, size) =>
      connection.invoke('resize_window', { instanceId, size: wholeSize(size) }),
    focus: (instanceId) => connection.invoke('focus_window', { instanceId }),
    current: () => connection.invoke('current_window'),
    list: () => connection.invoke('list_windows'),
    onEvent: (instanceId, handler) =>
      connection.watch((event) => {
        if ('window' in event && event.window.instanceId === instanceId) {
          handler(event);
        }
      }),
  };
}
