// @vitest-environment happy-dom
import type { ModuleManifest } from '@qordia/module';
import { createDesk } from '@qordia/testing';
import { afterEach, expect, it, vi } from 'vitest';

import manifest from '../qordia-module.json';
import auditLog, { KEPT } from './index';

const desk: Parameters<typeof createDesk>[0] = {
  platform: { id: 'test', name: 'Test' },
  apps: [
    { appId: 'blotter', title: 'Blotter', type: 'web', details: { url: 'blotter/index.html' } },
    { appId: 'chart', title: 'Chart', type: 'web', details: { url: 'chart/index.html' } },
  ],
};

afterEach(() => {
  document.body.replaceChildren();
  document.adoptedStyleSheets = [];
});

const lines = () => [...document.querySelectorAll('li')].map((item) => item.textContent);

const audited = () =>
  createDesk(desk, { modules: [{ manifest: manifest as ModuleManifest, definition: auditLog }] });

/** The FDC3 API of `appId` on `started`, joined to a user channel. */
async function joined(started: Awaited<ReturnType<typeof audited>>, appId: string) {
  const { fdc3 } = await started.connect(appId);
  await fdc3.joinUserChannel('fdc3.channel.1');
  return fdc3;
}

it('logs each broadcast and lets it through', async () => {
  const started = await audited();
  const blotter = await joined(started, 'blotter');
  const chart = await joined(started, 'chart');
  const heard: unknown[] = [];
  await chart.addContextListener('fdc3.instrument', (context) => heard.push(context));
  const instrument = { type: 'fdc3.instrument', id: { ticker: 'AAPL' } };
  await blotter.broadcast(instrument);

  await vi.waitFor(() => {
    expect(heard).toEqual([instrument]);
  });
  const [logged] = lines();
  expect(lines()).toHaveLength(1);
  expect(logged).toMatch(/ blotter on fdc3\.channel\.1: fdc3\.instrument$/);
});

it(`keeps the latest ${String(KEPT)} lines`, async () => {
  const blotter = await joined(await audited(), 'blotter');
  for (let n = 0; n <= KEPT; n += 1) {
    await blotter.broadcast({ type: `acme.n${String(n)}` });
  }
  const kept = lines();
  expect(kept).toHaveLength(KEPT);
  expect(kept[0]).toMatch(/: acme\.n1$/);
});
