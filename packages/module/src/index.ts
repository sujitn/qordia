/**
 * Write a Qordia module: code the desk runs in a window of its own, with the permissions its
 * `qordia-module.json` asks for.
 *
 * @packageDocumentation
 */
export {
  type Choice,
  type ChoiceApp,
  type ChoiceWindow,
  type CommandInfo,
  type DockItemInfo,
  type ModuleInfo,
  type ModuleManifest,
  type Monitor,
  type Position,
  QordiaError,
  type Rect,
  type Size,
  type WindowInfo,
} from '@qordia/protocol';
export type {
  NewNotification,
  NotificationAction,
  Notifications,
  Placement,
  UserChannels,
} from '@qordia/platform';
export type { Commands, Dock } from './commands';
export type { ModuleContext, ThisWindow } from './context';
export { type ModuleDefinition, defineModule, runModule } from './define';
export type { ChoiceRequest, IntentChoices } from './intents';
export type { ModuleNotifications, ShownNotification } from './notifications';
export type { SettingValue, Settings } from './settings';
