// `pnpm test:state`: checks in the real runtime that a desk comes back as it was. Windows only for
// now.
import { deepEqual, equal } from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';

import { call, closed, evaluate, info, invoke, openApp } from '../runtime/devtools.mjs';
import { build, drive, forget, testApp, writeDesk } from '../runtime/launch.mjs';

const DIR = 'target/state';
const LOG = `${DIR}/runtime.log`;
const ID = 'state-test';
const CHANNEL = 'fdc3.channel.1';
const INSTRUMENT = { type: 'fdc3.instrument', id: { ticker: 'IBM' } };
/** How long the desk takes to save itself: five seconds, and one for its pages. */
const AUTOSAVE = 7_000;

build();
forget(ID);
const desk = writeDesk(DIR, manifest());
await drive(desk, LOG, arrange);
await drive(desk, LOG, restore);
console.log('State: all checks passed.');

/**
 * Moves the chart, gives it a channel and state, and lets the desk save itself.
 * @param {number} port
 */
async function arrange(port) {
  const chart = await openApp(port, 'app-chart');
  const { instanceId } = await info(chart);
  await call(chart, 'move_window', { instanceId, position: { x: 333, y: 222 } });
  await call(chart, 'resize_window', { instanceId, size: { width: 555, height: 444 } });
  await evaluate(chart, `fdc3.joinUserChannel('${CHANNEL}')`);
  await evaluate(chart, `fdc3.broadcast(${JSON.stringify(INSTRUMENT)})`);
  const keep = invoke('save_app_state', { state: { zoom: 2 } });
  await evaluate(chart, `__QORDIA__.watch((e) => void (e.type === 'workspace.saving' && ${keep}))`);
  await sleep(AUTOSAVE);
}

/**
 * Checks the desk after a restart, then saves it, closes a window, and restores it.
 * @param {number} port
 */
async function restore(port) {
  await check(port);
  const chart = await openApp(port, 'app-chart');
  await call(chart, 'save_workspace', { name: 'Morning' });
  await evaluate(await openApp(port, 'app-blotter'), 'void setTimeout(close)');
  await closed(port, 'app-blotter', 10_000);
  await evaluate(
    chart,
    `void setTimeout(() => ${invoke('restore_workspace', { name: 'Morning' })})`,
  );
  await check(port);
}

/**
 * Checks that the desk is as `arrange` left it.
 * @param {number} port
 */
async function check(port) {
  // After a restore, this one opens only once the chart from before has closed.
  await openApp(port, 'app-blotter');
  const chart = await openApp(port, 'app-chart');
  const { position, size } = await info(chart);
  deepEqual(
    [position, size],
    [
      { x: 333, y: 222 },
      { width: 555, height: 444 },
    ],
  );
  deepEqual(await call(chart, 'get_saved_state'), { zoom: 2 });
  equal(await evaluate(chart, 'fdc3.getCurrentChannel().then((channel) => channel?.id)'), CHANNEL);
  const heard = `new Promise((hear) => fdc3.addContextListener('fdc3.instrument', hear))`;
  deepEqual(await evaluate(chart, heard), INSTRUMENT);
}

/** A desk of two apps that may manage workspaces. */
function manifest() {
  const apps = ['blotter', 'chart'].map((appId) => ({
    ...testApp(appId),
    permissions: ['workspaces.manage'],
  }));
  return {
    platform: { id: ID, name: 'State test', startWorkspace: 'all' },
    apps,
    workspaces: [{ id: 'all', title: 'All', apps: apps.map(({ appId }) => ({ appId })) }],
    state: { local: { autosaveSeconds: 5 } },
  };
}
