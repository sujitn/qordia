import type { ContextHandler } from '@finos/fdc3-standard';
import type { PlatformManifest } from '@qordia/protocol';

export type Context = Parameters<ContextHandler>[0];

export const instrument = (ticker: string): Context => ({
  type: 'fdc3.instrument',
  id: { ticker },
});

/** A desk of two apps, blotter and chart, which handles `ViewChart`, for the tests. */
export const manifest: PlatformManifest = {
  platform: { id: 'test', name: 'Test' },
  apps: [
    { appId: 'blotter', title: 'Blotter', type: 'web', details: { url: 'blotter/index.html' } },
    {
      appId: 'chart',
      title: 'Chart',
      type: 'web',
      details: { url: 'chart/index.html' },
      interop: {
        intents: {
          listensFor: { ViewChart: { displayName: 'View Chart', contexts: ['fdc3.instrument'] } },
        },
      },
    },
  ],
};
