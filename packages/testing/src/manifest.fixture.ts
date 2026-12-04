import type { ContextHandler } from '@finos/fdc3-standard';
import type { PlatformManifest } from '@qordia/protocol';

export type Context = Parameters<ContextHandler>[0];

export const instrument = (ticker: string): Context => ({
  type: 'fdc3.instrument',
  id: { ticker },
});

/**
 * A desk of two apps for the tests: blotter, and chart, which handles `ViewChart`. It may open and
 * control every app's windows, share state and manage workspaces.
 */
export const manifest: PlatformManifest = {
  platform: { id: 'test', name: 'Test' },
  apps: [
    { appId: 'blotter', title: 'Blotter', type: 'web', details: { url: 'blotter/index.html' } },
    {
      appId: 'chart',
      title: 'Chart',
      type: 'web',
      details: { url: 'chart/index.html' },
      permissions: ['apps.launch', 'windows.manage', 'state.shared', 'workspaces.manage'],
      interop: {
        intents: {
          listensFor: { ViewChart: { displayName: 'View Chart', contexts: ['fdc3.instrument'] } },
        },
      },
    },
  ],
};
