import type { PlatformManifest } from '@qordia/protocol';
import { describe, expect, it } from 'vitest';

import { createDesk } from './index';

const manifest: PlatformManifest = {
  platform: { id: 'test', name: 'Test' },
  apps: [
    { appId: 'blotter', title: 'Blotter', type: 'web', details: { url: 'blotter/index.html' } },
  ],
};

describe('createDesk', () => {
  it('connects an app to the real agent through the FINOS proxy', async () => {
    const desk = await createDesk(manifest);
    const fdc3 = await desk.connect('blotter');
    const info = await fdc3.getInfo();
    expect(info.provider).toBe('Qordia');
    expect(info.fdc3Version).toBe('2.2');
    expect(info.appMetadata).toMatchObject({ appId: 'blotter', title: 'Blotter' });
    expect(info.appMetadata.instanceId).toMatch(/^[0-9a-f-]{36}$/);
    expect(await fdc3.getCurrentChannel()).toBeNull();
  });

  it('refuses an app the manifest does not list', async () => {
    const desk = await createDesk(manifest);
    await expect(desk.connect('chart')).rejects.toThrow('the manifest has no app `chart`');
  });

  it('refuses a manifest with problems, naming them', async () => {
    const broken = { apps: [] } as unknown as PlatformManifest;
    await expect(createDesk(broken)).rejects.toThrow('platform');
  });
});
