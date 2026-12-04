/**
 * What Qordia adds to FDC3: the desk's windows, its events, its user's sign-in, state that apps keep,
 * and the app's own manifest entry.
 *
 * @packageDocumentation
 */
import { connection } from '@qordia/protocol';

import { createPlatform } from './platform';

export {
  type App,
  type ErrorCode,
  type PlatformError,
  type Position,
  QordiaError,
  type SessionState,
  type StateScope,
  type Size,
  type User,
  type WindowEvent,
  type WindowInfo,
} from '@qordia/protocol';
export type { Auth } from './auth';
export type { Events } from './events';
export { type Platform, type ThisApp, createPlatform } from './platform';
export type { SetOptions, State, StateOptions } from './state';
export type { Placement, Windows } from './windows';

export const { windows, events, app, auth, state } = createPlatform(connection);
