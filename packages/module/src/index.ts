/**
 * Write a Qordia module: code the desk runs in a window of its own, with the permissions its
 * `qordia-module.json` asks for.
 *
 * @packageDocumentation
 */
export { type ModuleInfo, type ModuleManifest, QordiaError } from '@qordia/protocol';
export type { ModuleContext, ThisWindow } from './context';
export { type ModuleDefinition, defineModule, runModule } from './define';
