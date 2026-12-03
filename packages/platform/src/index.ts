/**
 * What Qordia adds to FDC3: the desk's windows, its events, and the app's own manifest entry.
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
  type Size,
  type WindowEvent,
  type WindowInfo,
} from '@qordia/protocol';
export type { Events } from './events';
export { type Platform, type ThisApp, createPlatform } from './platform';
export type { Placement, Windows } from './windows';

export const { windows, events, app } = createPlatform(connection);
