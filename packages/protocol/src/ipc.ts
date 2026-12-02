import { Channel, invoke as tauriInvoke } from '@tauri-apps/api/core';

/**
 * Calls the runtime's IPC command `command`, as the page in an app window. Rejects with the
 * `PlatformError` the command fails with, including when the app's manifest does not grant
 * it.
 */
export function invoke<T = void>(command: string, args?: Record<string, unknown>): Promise<T> {
  return tauriInvoke<T>(`plugin:qordia|${command}`, args);
}

/**
 * A channel from the runtime to the page: pass it to a command as an argument, and each
 * message the runtime sends down it, as parsed JSON, reaches `onMessage` in the order sent.
 */
export function channel(onMessage: (message: unknown) => void): unknown {
  return new Channel(onMessage);
}
