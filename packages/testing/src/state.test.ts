import { describe, expect, it, vi } from 'vitest';

import { createDesk } from './index';
import { manifest } from './manifest.fixture';

describe('state', () => {
  it('keeps what an app sets, and tells its other windows', async () => {
    const desk = await createDesk(manifest);
    const [chart, other] = [await desk.connect('chart'), await desk.connect('chart')];
    const heard: unknown[] = [];
    const listener = await other.state.subscribe('zoom', (value) => heard.push(value));

    expect(await chart.state.get('zoom')).toBeNull();
    await chart.state.set('zoom', { level: 2 });
    expect(await other.state.get('zoom')).toEqual({ level: 2 });
    await chart.state.set('colour', 'red');
    await chart.state.set('zoom', 'shared', { scope: 'user' });
    await chart.state.delete('zoom');
    await listener.unsubscribe();
    await chart.state.set('zoom', 1);

    expect(heard).toEqual([null, { level: 2 }, null]);
    expect(await chart.state.get('zoom', { scope: 'user' })).toBe('shared');
  });

  it('refuses what an app may not do', async () => {
    const desk = await createDesk(manifest);
    const [blotter, chart] = [await desk.connect('blotter'), await desk.connect('chart')];

    const denied = { code: 'permission_denied' };
    const shared = { scope: 'user' } as const;
    await expect(blotter.state.get('theme', shared)).rejects.toMatchObject(denied);
    await expect(blotter.state.subscribe('theme', vi.fn(), shared)).rejects.toMatchObject(denied);
    await expect(chart.state.set('theme', undefined)).rejects.toMatchObject({
      code: 'invalid_input',
    });
    await chart.state.set('theme', 'dark');
    await expect(chart.state.set('theme', 'dark', { sensitive: true })).rejects.toMatchObject({
      code: 'conflict',
    });
  });
});
