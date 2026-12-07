import { type Broadcast, type ModuleManifest, defineModule } from '@qordia/module';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { createDesk } from './index';
import { type Context, instrument, manifest } from './manifest.fixture';

const guard: ModuleManifest = {
  id: 'acme.guard',
  version: '1.0.0',
  engine: '*',
  title: 'Guard',
  main: 'index.js',
  permissions: ['broadcasts.intercept'],
  contributes: {
    interceptors: [{ id: 'acme.guard.broadcasts', on: 'fdc3.broadcast' }],
  },
};
const contact: Context = { type: 'fdc3.contact', id: { email: 'ada@acme.example' } };

afterEach(() => {
  Reflect.deleteProperty(globalThis, 'fdc3');
});

describe('interceptors', () => {
  it('see each broadcast first, and stop the ones they block', async () => {
    const seen: Broadcast[] = [];
    let listening = false;
    const guarding = defineModule({
      async activate(ctx) {
        await ctx.interceptors.handle('acme.guard.broadcasts', (broadcast) => {
          seen.push(broadcast);
          return broadcast.context.type === 'fdc3.contact'
            ? { action: 'block', reason: 'no contacts on this desk' }
            : { action: 'pass' };
        });
        listening = true;
      },
    });
    const desk = await createDesk(manifest, {
      modules: [{ manifest: guard, definition: guarding }],
    });
    await vi.waitFor(() => {
      expect(listening).toBe(true);
    });
    const { fdc3: blotter } = await desk.connect('blotter');
    const { fdc3: chart } = await desk.connect('chart');
    await blotter.joinUserChannel('fdc3.channel.1');
    await chart.joinUserChannel('fdc3.channel.1');
    const heard: Context[] = [];
    await chart.addContextListener(null, (context) => heard.push(context));

    await blotter.broadcast(instrument('AAPL'));
    await vi.waitFor(() => {
      expect(heard).toEqual([instrument('AAPL')]);
    });
    expect(seen[0]).toMatchObject({
      source: { appId: 'blotter' },
      channelId: 'fdc3.channel.1',
      context: instrument('AAPL'),
    });

    await expect(blotter.broadcast(contact)).rejects.toThrow('AccessDenied');
    expect(seen.map((broadcast) => broadcast.context.type)).toEqual([
      'fdc3.instrument',
      'fdc3.contact',
    ]);
    await blotter.broadcast(instrument('MSFT'));
    await vi.waitFor(() => {
      expect(heard).toEqual([instrument('AAPL'), instrument('MSFT')]);
    });
  });
});
