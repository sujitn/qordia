import { type ModuleContext, type ModuleManifest, defineModule } from '@qordia/module';
import type { WindowEvent } from '@qordia/platform';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { createDesk } from './index';
import { manifest } from './manifest.fixture';

const picker: ModuleManifest = {
  id: 'acme.picker',
  version: '1.0.0',
  engine: '*',
  title: 'Channel picker',
  main: 'index.js',
  permissions: ['apps.launch', 'windows.manage', 'channels.manage'],
};

afterEach(() => {
  Reflect.deleteProperty(globalThis, 'fdc3');
});

describe('a channel picker', () => {
  it("lists the desk's apps and puts an app's window on a channel", async () => {
    let context: ModuleContext | undefined;
    const definition = defineModule({
      activate(ctx) {
        context = ctx;
      },
    });
    const desk = await createDesk(manifest, { modules: [{ manifest: picker, definition }] });
    const { fdc3: blotter } = await desk.connect('blotter');
    // The desk is made once every module has activated.
    if (!context) throw new Error('the module has not activated');
    const ctx = context;
    const apps = await ctx.windows.apps();
    expect(apps[0]).toMatchObject({ appId: 'blotter', title: 'Blotter' });

    const heard: WindowEvent[] = [];
    await ctx.events.on('window.channelChanged', (event) => heard.push(event));
    const windows = await ctx.windows.list();
    const window = windows.find((w) => w.appId === 'blotter');
    expect(window?.channel).toBeNull();
    await ctx.channels.join(window?.instanceId ?? '', 'fdc3.channel.2');
    expect(await blotter.getCurrentChannel()).toMatchObject({ id: 'fdc3.channel.2' });
    await vi.waitFor(() => {
      expect(heard.map((event) => event.window.channel)).toEqual(['fdc3.channel.2']);
    });
    await expect(ctx.channels.join(window?.instanceId ?? '', 'trades')).rejects.toMatchObject({
      code: 'not_found',
    });
  });
});
