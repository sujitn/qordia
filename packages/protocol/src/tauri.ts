/**
 * Tauri's IPC to the runtime's `qordia` plugin, for the runtime's preload. The package does not
 * publish it: an app reaches the runtime through `connection`.
 */
import { Channel, invoke } from '@tauri-apps/api/core';

import type { Ipc } from './connection';
import { QordiaError } from './error';

export const tauri: Ipc = {
  invoke: <T>(command: string, args?: Record<string, unknown>) =>
    invoke<T>(`plugin:qordia|${command}`, args).catch((error: unknown) => {
      throw typeof error === 'string' ? refusal(error) : QordiaError.from(error);
    }),
  channel: (onMessage) => new Channel(onMessage),
};

/** Tauri refuses a call itself with text: one its capability does not allow, or bad arguments. */
function refusal(message: string): QordiaError {
  if (message.includes('not allowed')) {
    return new QordiaError({ code: 'permission_denied', message });
  }
  const code = message.startsWith('invalid args') ? 'invalid_input' : 'internal';
  return new QordiaError({ code, message });
}
