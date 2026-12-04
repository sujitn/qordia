import { describe, expect, it, vi } from 'vitest';

import { type Context, instrument, manifest } from './manifest.fixture';
import { type TestApp, createDesk } from './index';

describe('workspaces', () => {
  it('opens the windows of a workspace with their channel and state', async () => {
    const restored = new Map<string, TestApp>();
    const onLaunch = (appId: string, app: TestApp): void => void restored.set(appId, app);
    const desk = await createDesk(manifest, { onLaunch });
    const [blotter, chart] = [await desk.connect('blotter'), await desk.connect('chart')];
    expect(await chart.app.getSavedState()).toBeNull();
    await chart.app.onSaveState(() => Promise.resolve({ zoom: 2 }));
    await chart.fdc3.joinUserChannel('fdc3.channel.1');
    await chart.fdc3.broadcast(instrument('IBM'));
    await chart.windows.move((await chart.windows.current()).instanceId, { x: 40, y: 50 });

    await chart.workspaces.save('Morning');
    expect(await chart.workspaces.list()).toEqual([
      { name: 'Morning', team: false, default: false },
    ]);
    await blotter.fdc3.joinUserChannel('fdc3.channel.2');
    await chart.workspaces.restore('Morning');
    await vi.waitFor(() => {
      expect([...restored.keys()].sort()).toEqual(['blotter', 'chart']);
    });

    const [newBlotter, newChart] = [restored.get('blotter'), restored.get('chart')];
    expect(await newBlotter?.fdc3.getCurrentChannel()).toBeNull();
    expect(await newChart?.app.getSavedState()).toEqual({ zoom: 2 });
    expect((await newChart?.windows.current())?.position).toEqual({ x: 40, y: 50 });
    expect((await newChart?.fdc3.getCurrentChannel())?.id).toBe('fdc3.channel.1');
    const heard: Context[] = [];
    await newChart?.fdc3.addContextListener('fdc3.instrument', (context) => {
      heard.push(context);
    });
    await vi.waitFor(() => {
      expect(heard).toEqual([instrument('IBM')]);
    });
  });

  it('deletes workspaces, and chooses the default', async () => {
    const chart = await (await createDesk(manifest)).connect('chart');
    await chart.workspaces.save('Morning');
    await chart.workspaces.setDefault('Morning');
    expect((await chart.workspaces.list())[0]?.default).toBe(true);
    await chart.workspaces.setDefault(null);
    expect((await chart.workspaces.list())[0]?.default).toBe(false);
    await chart.workspaces.delete('Morning');
    await expect(chart.workspaces.restore('Morning')).rejects.toMatchObject({ code: 'not_found' });
  });

  it('refuses apps without the permission', async () => {
    const blotter = await (await createDesk(manifest)).connect('blotter');
    const denied = { code: 'permission_denied' };
    await expect(blotter.workspaces.list()).rejects.toMatchObject(denied);
  });
});
