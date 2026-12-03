/**
 * Types generated from schemas/ plus the single IPC client. The only package that talks to
 * Tauri.
 *
 * @packageDocumentation
 */
export type * from './generated/index';
export { channel, invoke } from './ipc';
