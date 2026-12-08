/**
 * Types generated from schemas/ plus the single IPC client. The only package that talks to
 * Tauri.
 *
 * @packageDocumentation
 */
export type * from './generated/index';
export {
  type Connection,
  type DeskEvent,
  type Ipc,
  connection,
  createConnection,
  installConnection,
} from './connection';
export { QordiaError } from './error';
export { wholePosition, wholeSize } from './pixels';
