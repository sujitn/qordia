// `pnpm test:crashes`: crashes a page of the real runtime and then the runtime itself, and checks
// that each leaves a minidump on the computer and that, with no policy, nothing is sent. Then it
// starts the desk again with `CrashReportUrl` set and checks that both dumps are sent, as
// Crashpad sends them, and that a third start sends neither again. Windows only for now. See
// docs/telemetry.md.
import { deepEqual, equal, match, ok } from 'node:assert/strict';
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { hostname, userInfo } from 'node:os';
import { join, resolve } from 'node:path';
import { buffer } from 'node:stream/consumers';

import { command, openApp, poll } from '../runtime/devtools.mjs';
import {
  IDENTIFIER,
  build,
  crashed,
  drive,
  forget,
  listen,
  testApp,
  testPolicy,
  writeDesk,
} from '../runtime/launch.mjs';

const DIR = 'target/crashes';
const ID = 'crashes-test';
const LOCAL = process.env['LOCALAPPDATA'] ?? '';
/** The runtime's crash dumps, which every desk shares. */
const CRASHES = join(LOCAL, IDENTIFIER, 'crashes');
/** Where WebView2 writes the dumps of the desk's webviews. */
const REPORTS = join(LOCAL, `${IDENTIFIER}.${ID}`, 'EBWebView', 'Crashpad', 'reports');
/** The file whose making crashes a debug runtime. */
const CRASH_NOW = resolve(DIR, 'crash-now');
/** The code of the exception a debug runtime crashes with. */
const TEST_CRASH = 0xe0510001;

/**
 * @typedef {{ prod: string | undefined, ver: string | undefined, ptype: string | undefined,
 *   file: string | undefined }} Report
 */

build();
forget(ID);
mkdirSync(DIR, { recursive: true });
const manifest = {
  platform: { id: ID, name: 'Crashes test', startWorkspace: 'one' },
  apps: [testApp('blotter')],
  workspaces: [{ id: 'one', title: 'One', apps: [{ appId: 'blotter' }] }],
};
const desk = writeDesk(DIR, manifest);
const collector = await collecting();
try {
  const [runtime, webview] = await crash();
  await send(runtime, webview);
} finally {
  collector.close();
  forget(ID);
}
console.log('Crashes: all checks passed.');

/**
 * The blotter's page crashes, then, once WebView2 has kept the page's dump, the runtime does. Each
 * leaves a dump, and with no policy nothing is sent. Returns the names the dumps are kept as: the
 * runtime's, and the page's.
 * @returns {Promise<[string, string[]]>}
 */
async function crash() {
  rmSync(CRASH_NOW, { force: true });
  const before = new Set(files(CRASHES));
  const code = await crashed(
    desk,
    `${DIR}/runtime-crash.log`,
    async (port) => {
      const blotter = await openApp(port, 'app-blotter');
      const gone = (/** @type {{ method?: string }} */ it) =>
        it.method === 'Inspector.targetCrashed';
      await command(blotter, 'Page.crash', {}, 10_000, gone);
      const kept = () => Promise.resolve(dumps(REPORTS).length > 0 || undefined);
      await poll(kept, 30_000, 'WebView2 kept no dump of the page');
      writeFileSync(CRASH_NOW, '');
    },
    { QORDIA_TEST_CRASH: CRASH_NOW },
  );
  equal(code, TEST_CRASH, 'the runtime crashed as the test asked');
  const fresh = () => files(CRASHES).filter((name) => !before.has(name));
  const runtime = await poll(
    () => Promise.resolve(fresh().find((name) => /^runtime-.+\.dmp$/.test(name))),
    10_000,
    'the runtime kept no dump of its crash',
  );
  deepEqual(collector.reports(), [], 'with no policy, nothing is sent');
  const webview = dumps(REPORTS);
  console.log(`Kept ${runtime} in ${CRASHES}, and WebView2 kept ${webview.join(', ')}.`);
  return [runtime, webview.map((name) => `webview-${name}`)];
}

/**
 * With `CrashReportUrl`, the desk sends the dump `runtime` and the webview's dumps `webview` as it
 * starts, and marks them sent. The next start sends neither again.
 * @param {string} runtime
 * @param {string[]} webview
 */
async function send(runtime, webview) {
  const run = testPolicy(DIR, 'send', { CrashReportUrl: `${collector.url}minidump` });
  const sent = (/** @type {string} */ name) => collector.reports().find((it) => it.file === name);
  const all = () => Promise.resolve([runtime, ...webview].every(sent) || undefined);
  await drive(desk, `${DIR}/runtime-send.log`, () => poll(all, 30_000, 'not all sent'), run);
  const [ofRuntime, ...ofWebview] = [runtime, ...webview].map(sent);
  equal(ofRuntime?.ptype, 'runtime');
  ok(ofWebview.every((report) => report?.ptype === 'webview'));
  for (const report of collector.reports()) {
    equal(report.prod, 'Qordia');
    match(report.ver ?? '', /^\d+\.\d+\.\d+/);
    const said = JSON.stringify(report).toLowerCase();
    for (const secret of [userInfo().username, hostname()]) {
      ok(!said.includes(secret.toLowerCase()), `a report's fields hold no ${secret}`);
    }
  }
  ok(files(CRASHES).includes(`${runtime}.sent`), 'the dump is marked sent');
  deepEqual(dumps(REPORTS), [], "WebView2's dumps are moved, not copied");
  console.log(`Sent ${String(collector.reports().length)} dump(s), each in Crashpad's form.`);

  collector.reset();
  const log = `${DIR}/runtime-again.log`;
  const looked = () =>
    Promise.resolve(/crash dumps to send.* dumps=0/.test(read(log)) || undefined);
  await drive(desk, log, () => poll(looked, 30_000, 'the desk did not look for dumps'), run);
  deepEqual(collector.reports(), [], 'a dump is sent once');
}

/**
 * The names of the files in `folder`, none if there is no such folder.
 * @param {string} folder
 */
function files(folder) {
  return existsSync(folder) ? readdirSync(folder) : [];
}

/**
 * The names of the dumps in `folder`.
 * @param {string} folder
 */
function dumps(folder) {
  return files(folder).filter((name) => name.endsWith('.dmp'));
}

/**
 * What the file `log` holds so far.
 * @param {string} log
 */
function read(log) {
  return existsSync(log) ? readFileSync(log, 'utf8') : '';
}

/** A place that takes crash reports, and keeps the fields of each. */
async function collecting() {
  /** @type {Report[]} */
  let reports = [];
  const server = createServer((request, response) => {
    buffer(request).then(
      (body) => {
        reports.push(fields(body.toString('latin1')));
        response.end();
      },
      () => response.destroy(),
    );
  });
  const port = await listen(server);
  return {
    url: `http://127.0.0.1:${String(port)}/`,
    reports: () => reports,
    reset: () => {
      reports = [];
    },
    close: () => server.close(),
  };
}

/**
 * The fields of the multipart form `form`, and the name of its dump.
 * @param {string} form
 * @returns {Report}
 */
function fields(form) {
  const field = (/** @type {string} */ name) =>
    new RegExp(`name="${name}"\\r\\n\\r\\n([^\\r]*)\\r\\n`).exec(form)?.[1];
  const file = /name="upload_file_minidump"; filename="([^"]+)"/.exec(form)?.[1];
  return { prod: field('prod'), ver: field('ver'), ptype: field('ptype'), file };
}
