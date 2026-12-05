// The second half of `pnpm test:state`: a layout saved on one computer opens on another, edits made
// offline sync later, and sensitive state never leaves the computer. It uses the runtime the first
// half built.
import { deepEqual, equal, match, ok } from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';

import { call, closed, info, openApp, page, poll } from '../runtime/devtools.mjs';
import { drive, forget, testApp, writeDesk } from '../runtime/launch.mjs';
import { LAUNCHER, clickSignIn, serveSignIn } from '../sign-in/serve.mjs';
import { signIn } from '../sign-in/user.mjs';
import { serveState } from './service.mjs';

const DIR = 'target/sync';
const LOG = `${DIR}/runtime.log`;
const ID = 'sync-test';
const POSITION = { x: 333, y: 222 };
const SIZE = { width: 555, height: 444 };
/** In the name and the value of a sensitive key. */
const SECRET = 'Zq7secretXw3';

const service = await serveState();
const { issuer, env, close } = await serveSignIn((url) => signIn(url, 'alice'));
const desk = writeDesk(DIR, manifest());
try {
  forget(ID);
  await drive(desk, LOG, atHome, env);
  forget(ID);
  await drive(desk, LOG, atTheOffice, env);
  console.log('Sync: all checks passed.');
} finally {
  service.close();
  close();
}

/**
 * Saves a layout and state, some of it offline, and signs out.
 * @param {number} port
 */
async function atHome(port) {
  await clickSignIn(await page(port, LAUNCHER, 60_000));
  const chart = await openApp(port, 'app-chart');
  const { instanceId } = await info(chart);
  await call(chart, 'move_window', { instanceId, position: POSITION });
  await call(chart, 'resize_window', { instanceId, size: SIZE });
  await call(chart, 'save_app_state', { state: { zoom: 2 } });
  await call(chart, 'save_workspace', { name: 'Morning' });
  await call(chart, 'set_default_workspace', { name: 'Morning' });
  await call(chart, 'set_state', { key: SECRET, value: SECRET, sensitive: true });
  await call(chart, 'set_state', { key: 'theme', value: 'dark' });
  await arrives('"dark"');

  service.down = true;
  const before = service.requests.length;
  await call(chart, 'set_state', { key: 'note', value: 'offline' });
  await poll(() => Promise.resolve(service.requests[before]), 10_000, 'the desk did not try');
  ok(!has('"offline"'), 'the service was down');
  service.down = false;
  await arrives('"offline"');

  await call(chart, 'sign_out');
  await closed(port, '//app-', 10_000);
}

/**
 * Signs in on a computer that has nothing of the user's, and finds the desk as it was.
 * @param {number} port
 */
async function atTheOffice(port) {
  await clickSignIn(await page(port, LAUNCHER, 60_000));
  const chart = await openApp(port, 'app-chart');
  // Until the window has moved to its saved place, the page may see another.
  await sleep(500);
  const { position, size } = await info(chart);
  deepEqual([position, size], [POSITION, SIZE]);
  deepEqual(await call(chart, 'get_saved_state'), { zoom: 2 });
  equal(await call(chart, 'get_state', { key: 'note' }), 'offline');
  equal(await call(chart, 'get_state', { key: SECRET }), null);
  await call(chart, 'sign_out');
  await closed(port, '//app-', 10_000);

  const sent = service.requests.join('\n');
  ok(sent.includes('/state/app/') && sent.includes('"dark"'), 'the record has what desks send');
  ok(!sent.includes(SECRET), 'a sensitive key left the computer');
  const [, claims = ''] = /Bearer [\w-]+\.([\w-]+)/.exec(sent) ?? [];
  match(Buffer.from(claims, 'base64url').toString(), /"aud":"state"/);
}

/** @param {string} value */
function has(value) {
  return [...service.documents.values()].some(({ body }) => body.includes(value));
}

/**
 * Waits until the service has a document with `value` in it.
 * @param {string} value
 */
async function arrives(value) {
  const check = () => Promise.resolve(has(value) || undefined);
  await poll(check, 30_000, `${value} did not reach the service`);
}

/** A desk with one app, whose user signs in. */
function manifest() {
  const chart = { ...testApp('chart'), permissions: ['workspaces.manage', 'auth.signOut'] };
  return {
    platform: { id: ID, name: 'Sync test', startWorkspace: 'all' },
    auth: { issuer, clientId: 'desk', scopes: ['profile', 'state'] },
    apps: [chart],
    workspaces: [{ id: 'all', title: 'All', apps: [{ appId: 'chart' }] }],
    state: { remote: { url: service.url, scopes: ['state'] } },
  };
}
