// The second half of `pnpm test:state`: a layout saved on one computer opens on another, edits made
// offline sync later, a stale write gets 412 and the desk keeps the newer edit, as ADR 0007 says,
// and sensitive state never leaves the computer, nor anything of the database reaches it. A desk
// with `state.local.mode` `memory` does the same, and writes nothing of the user's to disk. The
// desks talk to `@qordia/storage-server`, with documents in memory, or in the database of the
// provider named, such as `node tools/state/sync.mjs @qordia/storage-sqlserver`.
import { deepEqual, equal, ok } from 'node:assert/strict';
import { readdirSync } from 'node:fs';
import { basename, sep } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { isDeepStrictEqual } from 'node:util';

import { MemoryProvider } from '@qordia/storage-provider-kit';

import { call, closed, evaluate, info, invoke, openApp, page, poll } from '../runtime/devtools.mjs';
import { build, deskFolders, drive, forget, testApp, writeDesk } from '../runtime/launch.mjs';
import { recordDesk } from '../runtime/record.mjs';
import { AUDIENCE } from '../sign-in/provider.mjs';
import { SIGN_IN_PAGE, clickSignIn, serveSignIn } from '../sign-in/serve.mjs';
import { signIn } from '../sign-in/user.mjs';
import {
  DATABASES,
  SECRET as PASSWORD,
  createProvider,
  startDatabase,
} from '../storage/databases.mjs';
import { scan } from './scan.mjs';
import { serveState } from './service.mjs';

/** @typedef {import('../runtime/devtools.mjs').Page} Page */
/** @typedef {import('./service.mjs').Sent} Sent */
/** @typedef {Awaited<ReturnType<typeof serveState>>} Service */
/** @typedef {ReturnType<typeof recordDesk>} Recorder */
/** @typedef {{ id: string, memory: boolean }} Desk */
/** @typedef {ReturnType<typeof scan>} Scan */

/** A desk that keeps its own copy of the user's documents on disk, as desks do, and one in memory. */
const DESKS = [
  { id: 'sync-test', memory: false },
  { id: 'sync-memory', memory: true },
];
const POSITION = { x: 333, y: 222 };
const SIZE = { width: 555, height: 444 };
/** Where the chart is when this desk saves the layout that another desk's newer one beats. */
const BEATEN = { x: 444, y: 111 };
/** The end of the path of the layout that two desks save at once. */
const RACE = '/workspace/Race';
/** In the name and the value of a sensitive key. */
const SECRET = 'Zq7secretXw3';
/**
 * Put in the manifest, the desk's state and a page's storage, to show that the scan for credentials
 * finds what is there.
 */
const MARKS = { manifest: 'Qm4manifestPv8', state: 'Qm4statePv8', page: 'Qm4pagePv8' };
/** How long the desk may take to sync, in ms. */
const SYNCED = 30_000;

build();
const [named] = process.argv.slice(2);
const database = DATABASES.find(({ provider }) => provider === named);
if (named !== undefined && database === undefined) throw new Error(`no provider is named ${named}`);
const started = database && (await startDatabase(database));
/** What the pages of the desks and the runtime said to each other. */
const said = /** @type {string[]} */ ([]);
/**
 * What to stop at the end, the last started first.
 * @type {(() => unknown)[]}
 */
const stops = [() => started?.stop()];
try {
  const provider = database ? await createProvider(database.provider, started?.env ?? {}) : null;
  const documents = provider ?? new MemoryProvider();
  stops.unshift(() => documents.close());
  const signing = await serveSignIn((url) => signIn(url, 'alice'));
  stops.unshift(signing.close);
  const service = await serveState(documents, signing.issuer);
  stops.unshift(() => {
    service.close();
  });
  for (const desk of DESKS) {
    await service.clear();
    said.length = 0;
    await check(desk, service, signing);
  }
  console.log(`Sync on ${named ?? 'memory'}: all checks passed.`);
} finally {
  for (const stop of stops) {
    try {
      await stop();
    } catch (error) {
      console.error('cannot stop what the test started:', error);
    }
  }
}

/**
 * Runs `desk` at home, then at the office, and checks what it kept and said.
 * @param {Desk} desk
 * @param {Service} service
 * @param {Awaited<ReturnType<typeof serveSignIn>>} signing
 */
async function check(desk, service, signing) {
  const dir = `target/${desk.id}`;
  const log = `${dir}/runtime.log`;
  const written = writeDesk(dir, manifest(desk, service.url, signing.issuer));
  forget(desk.id);
  const home = recorded((port, recorder) => atHome(port, service, recorder));
  await drive(written, log, home, signing.env);
  const found = checkNoCredential(dir, desk, service, signing.env);
  if (desk.memory) checkNothingKept(desk, found);
  else checkControls(desk, found);
  forget(desk.id);
  await drive(written, log, recorded(atTheOffice), signing.env);
  const later = checkNoCredential(dir, desk, service, signing.env);
  if (desk.memory) checkNothingKept(desk, later);
  checkWhatWasSent(service.requests);
  console.log(`${desk.id}: all checks passed.`);
}

/**
 * Saves a layout and state, some of it offline, races another desk, and signs out.
 * @param {number} port
 * @param {Service} service
 * @param {Recorder} recorder
 */
async function atHome(port, service, recorder) {
  await clickSignIn(await page(port, SIGN_IN_PAGE, 60_000));
  const chart = await openApp(port, 'app-chart');
  await recorder.watch(chart);
  await evaluate(chart, `localStorage.setItem('mark', '${MARKS.page}')`);
  await call(chart, 'set_state', { key: 'mark', value: MARKS.state });
  const { instanceId } = await info(chart);
  await call(chart, 'move_window', { instanceId, position: POSITION });
  await call(chart, 'resize_window', { instanceId, size: SIZE });
  await call(chart, 'save_app_state', { state: { zoom: 2 } });
  await call(chart, 'save_workspace', { name: 'Morning' });
  await call(chart, 'set_default_workspace', { name: 'Morning' });
  await call(chart, 'set_state', { key: SECRET, value: SECRET, sensitive: true });
  await call(chart, 'set_state', { key: 'theme', value: 'dark' });
  await arrives(service, '"dark"');

  service.down = true;
  const before = service.requests.length;
  await call(chart, 'set_state', { key: 'note', value: 'offline' });
  // A pass of sync stops at its first refusal. The stream of changes, which ends, tries again too.
  const tried = () =>
    Promise.resolve(
      service.requests
        .slice(before)
        .find(({ path, status }) => status === 503 && !path.endsWith('/events')),
    );
  await poll(tried, 10_000, 'the desk did not try to save while the service was down');
  ok(!(await service.has('"offline"')), 'the service was down');
  service.down = false;
  await arrives(service, '"offline"');

  const restored = await race(port, service, chart, instanceId);
  await call(restored, 'sign_out');
  await closed(port, '//app-', 10_000);
}

/**
 * Saves the layout `Race`, and saves it again just as another desk saves a newer one. The stale write
 * gets 412, and the desk takes the newer one, which has the chart at `POSITION`. Returns the chart's
 * page after the desk restores it.
 * @param {number} port
 * @param {Service} service
 * @param {Page} chart
 * @param {string} instanceId
 */
async function race(port, service, chart, instanceId) {
  await call(chart, 'save_workspace', { name: 'Race' });
  const from = (await answered(service, 'PUT', 204)) + 1;
  service.before = async (sent) => {
    if (!writesRace(sent)) return;
    service.before = undefined;
    await newerElsewhere(service.direct, sent);
  };
  await call(chart, 'move_window', { instanceId, position: BEATEN });
  await call(chart, 'save_workspace', { name: 'Race' });
  const stale = await answered(service, 'PUT', 412, from);
  await answered(service, 'GET', 200, stale);
  // Nothing happening takes a while to see: the desk would save what it read in the same pass.
  await sleep(2_000);
  ok(!service.requests.slice(stale + 1).some(writesRace), 'the desk wrote its stale layout again');
  ok(await service.has('"elsewhere"'), 'the service lost the newer layout');
  await evaluate(chart, `void setTimeout(() => ${invoke('restore_workspace', { name: 'Race' })})`);
  const restored = await openApp(port, 'app-chart', new Set([chart.id]));
  await movedTo(restored, { position: POSITION });
  return restored;
}

/**
 * Signs in on a computer that has nothing of the user's, and finds the desk as it was.
 * @param {number} port
 */
async function atTheOffice(port) {
  await clickSignIn(await page(port, SIGN_IN_PAGE, 60_000));
  const chart = await openApp(port, 'app-chart');
  await movedTo(chart, { position: POSITION, size: SIZE });
  deepEqual(await call(chart, 'get_saved_state'), { zoom: 2 });
  equal(await call(chart, 'get_state', { key: 'note' }), 'offline');
  equal(await call(chart, 'get_state', { key: SECRET }), null);
  await call(chart, 'sign_out');
  await closed(port, '//app-', 10_000);
}

/**
 * Waits until the window of `target` is at `place`, as it moves there after it opens.
 * @param {Page} target
 * @param {Partial<import('../runtime/devtools.mjs').WindowInfo>} place
 */
async function movedTo(target, place) {
  const there = async () => {
    const found = await info(target);
    return isDeepStrictEqual({ ...found, ...place }, found) || undefined;
  };
  await poll(there, 10_000, `the window did not move to ${JSON.stringify(place)}`);
}

/**
 * `test`, which records in `said` what the pages and the runtime say to each other.
 * @template T
 * @param {(port: number, recorder: Recorder) => Promise<T>} test
 */
function recorded(test) {
  return async (/** @type {number} */ port) => {
    const recorder = recordDesk(port);
    try {
      return await test(port, recorder);
    } finally {
      said.push(await recorder.stop());
    }
  };
}

/**
 * Checks that no file of `desk`, in its folders or in `dir`, nor what its pages and the runtime
 * said, nor what it sent the service, nor the runtime's environment `env` has the database's
 * password or address. Returns the scan.
 * @param {string} dir
 * @param {Desk} desk
 * @param {Service} service
 * @param {Record<string, string>} env
 */
function checkNoCredential(dir, desk, service, env) {
  const texts = {
    ipc: said.join('\n'),
    traffic: service.requests.map(({ text }) => text).join('\n'),
    environment: JSON.stringify({ ...process.env, ...env }),
  };
  const found = scan([dir, ...deskFolders(desk.id)], texts);
  for (const needle of [PASSWORD, ...(started ? [started.address] : [])]) {
    deepEqual(found.where(needle), [], 'the desk learned how to reach the database');
  }
  console.log(`No credential in the ${String(found.count)} files and records scanned.`);
  return found;
}

/**
 * Whether a file is in a folder of `desk`.
 * @param {Desk} desk
 */
function inFoldersOf(desk) {
  const folders = deskFolders(desk.id);
  return (/** @type {string} */ at) => folders.some((folder) => at.startsWith(folder));
}

/**
 * Checks that the scan `found` each of `MARKS` where `desk` put it, and the runtime's log.
 * @param {Desk} desk
 * @param {Scan} found
 */
function checkControls(desk, found) {
  const inFolders = inFoldersOf(desk);
  /** @type {[string, (at: string) => boolean][]} */
  const controls = [
    [MARKS.manifest, (at) => at.endsWith('qordia.json')],
    // In its folders as `checkNothingKept` has them, which shows that it can find the state there.
    [MARKS.state, (at) => inFolders(at) && basename(at).startsWith('state.db')],
    [MARKS.state, (at) => at === 'ipc'],
    [MARKS.state, (at) => at === 'traffic'],
    [MARKS.page, (at) => at.includes(`${sep}EBWebView${sep}`)],
    ['app.launched', (at) => at.endsWith('runtime.log')],
  ];
  for (const [mark, place] of controls) {
    ok(found.where(mark).some(place), `the scan did not find ${mark} where it is`);
  }
}

/**
 * Checks that `desk`, which keeps the user's documents in memory, wrote none of them in its folders,
 * which the scan `found` read. WebView2 keeps files of its own there.
 * @param {Desk} desk
 * @param {Scan} found
 */
function checkNothingKept(desk, found) {
  const folders = deskFolders(desk.id);
  ok(folders.length > 0, 'the desk has no folder for the scan to read');
  const files = folders.flatMap((folder) => readdirSync(folder));
  ok(!files.some((name) => name.startsWith('state.db')), 'the desk made a file of documents');
  deepEqual(
    found.where(MARKS.state).filter(inFoldersOf(desk)),
    [],
    'the state was written to disk',
  );
}

/**
 * Checks the record of what desks sent the service.
 * @param {Sent[]} requests
 */
function checkWhatWasSent(requests) {
  const sent = requests.map(({ text }) => text).join('\n');
  ok(sent.includes('/state/app/') && sent.includes('"dark"'), 'the record has what desks send');
  ok(!sent.includes(SECRET), 'a sensitive key left the computer');
  const [, claims = ''] = requests[0]?.authorization.split('.') ?? [];
  /** @type {unknown} */
  const token = JSON.parse(Buffer.from(claims, 'base64url').toString());
  equal(/** @type {{ aud?: unknown }} */ (token).aud, AUDIENCE);
}

/**
 * Whether `sent` writes the layout that two desks save at once.
 * @param {Sent} sent
 */
function writesRace({ method, path }) {
  return method !== 'GET' && path.endsWith(RACE);
}

/**
 * Waits until a request of `method` to the layout that two desks save at once has the answer
 * `status`, from the request at `from` on, and returns where it is in the record of `service`.
 * Throws the error of its proxy, if it has one.
 * @param {Service} service
 * @param {string} method
 * @param {number} status
 * @param {number} [from]
 */
async function answered(service, method, status, from = 0) {
  const find = () => {
    if (service.failure !== undefined) throw service.failure;
    const at = service.requests.findIndex(
      (sent, index) =>
        index >= from &&
        sent.method === method &&
        sent.path.endsWith(RACE) &&
        sent.status === status,
    );
    return Promise.resolve(at < 0 ? undefined : at);
  };
  return poll(find, SYNCED, `no ${method} ${RACE} got ${String(status)}`);
}

/**
 * Saves, as another desk, a newer revision of the document that `sent` writes, with its token, to the
 * service at `direct`.
 * @param {string} direct
 * @param {Sent} sent
 */
async function newerElsewhere(direct, { url, authorization }) {
  const got = await fetch(`${direct}${url}`, { headers: { authorization } });
  equal(got.status, 200);
  const document = /** @type {{ revision: unknown }} */ (await got.json());
  document.revision = { at: Date.now() + 3_600_000, by: 'elsewhere' };
  const headers = { authorization, 'if-match': got.headers.get('etag') ?? '' };
  const body = JSON.stringify(document);
  const put = await fetch(`${direct}${url}`, { method: 'PUT', headers, body });
  equal(put.status, 204);
}

/**
 * Waits until `service` has a document with `value` in it.
 * @param {Service} service
 * @param {string} value
 */
async function arrives(service, value) {
  const check = async () => (await service.has(value)) || undefined;
  await poll(check, SYNCED, `${value} did not reach the service`);
}

/**
 * The manifest of `desk`, with one app, whose user signs in at `issuer`, with its state service at
 * `url`.
 * @param {Desk} desk
 * @param {string} url
 * @param {string} issuer
 */
function manifest(desk, url, issuer) {
  const chart = { ...testApp('chart'), permissions: ['workspaces.manage', 'auth.signOut'] };
  const remote = { url, scopes: ['state'] };
  return {
    platform: { id: desk.id, name: `Sync test ${MARKS.manifest}`, startWorkspace: 'all' },
    auth: { issuer, clientId: 'desk', scopes: ['profile', 'state'] },
    apps: [chart],
    workspaces: [{ id: 'all', title: 'All', apps: [{ appId: 'chart' }] }],
    state: desk.memory ? { local: { mode: 'memory' }, remote } : { remote },
  };
}
