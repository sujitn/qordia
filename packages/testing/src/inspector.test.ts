import { type ModuleContext, type ModuleManifest, defineModule } from '@qordia/module';
import { afterEach, describe, expect, it } from 'vitest';

import { type TestDesk, createDesk } from './index';
import { instrument, manifest } from './manifest.fixture';

const inspector: ModuleManifest = {
  id: 'acme.inspector',
  version: '1.0.0',
  engine: '*',
  title: 'Inspector',
  main: 'index.js',
  permissions: ['desk.inspect'],
};

afterEach(() => {
  Reflect.deleteProperty(globalThis, 'fdc3');
});

/** A desk with the inspector, started as `--dev` does when `dev` is set, and its context. */
async function inspected(dev: boolean): Promise<{ desk: TestDesk; ctx: ModuleContext }> {
  let context: ModuleContext | undefined;
  const definition = defineModule({
    activate(ctx) {
      context = ctx;
    },
  });
  const desk = await createDesk(manifest, { dev, modules: [{ manifest: inspector, definition }] });
  if (context === undefined) {
    throw new Error('the inspector did not activate');
  }
  return { desk, ctx: context };
}

describe('inspector', () => {
  it('sees the windows, modules, channels and what happened on a desk started with --dev', async () => {
    const { desk, ctx } = await inspected(true);
    const { fdc3: blotter } = await desk.connect('blotter');
    await blotter.joinUserChannel('fdc3.channel.1');
    await blotter.broadcast(instrument('AAPL'));

    const snapshot = await ctx.inspector.snapshot();
    expect(snapshot.windows.map((window) => window.appId)).toEqual(['blotter']);
    expect(snapshot.modules).toEqual([
      expect.objectContaining({ id: 'acme.inspector', permissions: ['desk.inspect'] }),
    ]);
    expect(snapshot.channels[0]?.contexts[0]?.context).toEqual(instrument('AAPL'));
    const blotterId = snapshot.windows[0]?.instanceId;
    expect(snapshot.instances).toContainEqual(
      expect.objectContaining({ instanceId: blotterId, channel: 'fdc3.channel.1' }),
    );
    expect(snapshot.activity).toContainEqual(
      expect.objectContaining({
        what: 'broadcastRequest',
        detail: 'fdc3.instrument fdc3.channel.1',
      }),
    );
  });

  it('is refused on a desk not started with --dev', async () => {
    const { ctx } = await inspected(false);
    await expect(ctx.inspector.snapshot()).rejects.toMatchObject({
      code: 'permission_denied',
      message: '`desk.inspect` works only on a desk started with `--dev`',
    });
  });
});
