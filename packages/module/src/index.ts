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
  type ModuleInfo,
  type ModuleManifest,
  type Monitor,
  type Position,
  QordiaError,
  type Rect,
  type Size,
} from '@qordia/protocol';
export type { Placement } from '@qordia/platform';
export type { ModuleContext, ThisWindow } from './context';
export { type ModuleDefinition, defineModule, runModule } from './define';
export type { ChoiceRequest, IntentChoices } from './intents';
