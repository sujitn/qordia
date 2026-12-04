import { describe, expect, it, vi } from 'vitest';

import { createDesk } from './index';
import { type Context, instrument, manifest } from './manifest.fixture';

const INSTRUMENT = instrument('AAPL');

describe('app calls', () => {
  it('opens an app, which takes the context through its listener', async () => {
    const heard: Context[] = [];
    const desk = await createDesk(manifest, {
      onLaunch: async (_appId, { fdc3 }) => {
        await fdc3.addContextListener('fdc3.instrument', (context) => heard.push(context));
      },
    });
    const { fdc3: blotter } = await desk.connect('blotter');

    const opened = await blotter.open({ appId: 'chart' }, INSTRUMENT);

    expect(opened.appId).toBe('chart');
    await vi.waitFor(() => {
      expect(heard).toEqual([INSTRUMENT]);
    });
    const instances = await blotter.findInstances({ appId: 'chart' });
    expect(instances.map((app) => app.instanceId)).toEqual([opened.instanceId]);
  });

  it('closes its own window', async () => {
    const desk = await createDesk(manifest);
    const { fdc3: blotter } = await desk.connect('blotter');
    const { fdc3: chart } = await desk.connect('chart');
    expect(await blotter.findInstances({ appId: 'chart' })).toHaveLength(1);

    // Nothing answers a page whose window has closed.
    chart.close().catch(() => undefined);

    await vi.waitFor(async () => {
      expect(await blotter.findInstances({ appId: 'chart' })).toEqual([]);
    });
  });

  it('reports an onLaunch that fails', async () => {
    const report = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const bug = new Error('a bug in the test');
    const desk = await createDesk(manifest, { onLaunch: () => Promise.reject(bug) });
    const { fdc3: blotter } = await desk.connect('blotter');

    await blotter.open({ appId: 'chart' });

    await vi.waitFor(() => {
      expect(report).toHaveBeenCalledWith('Qordia: the test desk could not start chart', bug);
    });
    report.mockRestore();
  });

  it('describes an app, and refuses to open one the desk lacks', async () => {
    const desk = await createDesk(manifest);
    const { fdc3: blotter } = await desk.connect('blotter');

    expect(await blotter.getAppMetadata({ appId: 'chart' })).toMatchObject({ title: 'Chart' });
    await expect(blotter.open({ appId: 'news' })).rejects.toThrow('AppNotFound');
  });
});
