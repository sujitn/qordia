import type { ModuleInfo, ModuleManifest } from '@qordia/module';
import { createDesk } from '@qordia/testing';
import { vi } from 'vitest';

import manifest from '../qordia-module.json';

const app = (appId: string, title: string) => ({
  appId,
  title,
  type: 'web' as const,
  details: { url: `${appId}/index.html` },
});
export const desk: Parameters<typeof createDesk>[0] = {
  platform: { id: 'test', name: 'Test' },
  apps: [
    app('blotter', 'Blotter'),
    { ...app('chart', 'Chart'), icons: [{ src: 'chart/icon.png' }] },
  ],
};
/** A permission a desk may grant a module. */
type Permission = ModuleInfo['permissions'][number];

/**
 * The dock's manifest, with the id `id` and its command's to match, asking for the permissions it
 * does but `withheld`, as a desk that does not grant those gives it.
 */
export function renamed(id: string, withheld: readonly Permission[] = []): ModuleManifest {
  const own = manifest as ModuleManifest;
  const commands = [{ id: `${id}.show`, title: 'Show the dock', tray: true }];
  const permissions = (own.permissions ?? []).filter((granted) => !withheld.includes(granted));
  return { ...own, id, permissions, contributes: { ...own.contributes, commands } };
}

/** Takes away what a test left on the page. */
export function cleanUp(): void {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
  document.adoptedStyleSheets = [];
  Reflect.deleteProperty(globalThis, 'fdc3');
  Reflect.deleteProperty(globalThis, '__QORDIA__');
}
