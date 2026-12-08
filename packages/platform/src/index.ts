/**
 * What Qordia adds to FDC3: the desk's windows, its events, its user's sign-in, state that apps keep,
 * workspaces, notifications, putting windows on user channels, and the app's own manifest entry.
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
  type WorkspaceInfo,
} from '@qordia/protocol';
export type { ThisApp } from './app';
export type { Auth } from './auth';
export type { UserChannels } from './channels';
export type { Events } from './events';
export type { NewNotification, NotificationAction, Notifications } from './notifications';
export { type Platform, createPlatform } from './platform';
export type { SetOptions, State, StateOptions } from './state';
export type { Placement, Windows } from './windows';
export type { Workspaces } from './workspaces';

export const { windows, events, app, auth, state, workspaces, notifications, channels } =
  createPlatform(connection);
