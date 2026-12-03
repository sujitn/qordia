// `pnpm conformance`: runs the FINOS FDC3 2.2 conformance suite against the Qordia runtime, in
// real windows, and fails unless every test runs and passes. Windows only for now: it drives the
// webviews over WebView2's DevTools protocol. See docs/conformance.md.
import { spawn } from 'node:child_process';
import { createWriteStream, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';

import { evaluate, page, until } from './devtools.mjs';
import { DIR, buildSuite, listen, run, serveSuite, writeDesk } from './suite.mjs';

const RUNTIME = `${process.env['CARGO_TARGET_DIR'] ?? 'target'}/debug/qordia-shell.exe`;
const CONFORMANCE_APP = '/apps/app/index.html';
const LOG = `${DIR}/runtime.log`;
const WEBVIEW2_POLICY =
  'HKLM\\Software\\Policies\\Microsoft\\Edge\\WebView2\\AdditionalBrowserArguments';
/** The manual tests a user answers in the resolver; the harness picks the first app offered. */
const RESOLVER_TESTS = [
  'fdc3.ResolveAmbiguousIntentTarget',
  'fdc3.ResolveAmbiguousContextTarget',
  'fdc3.ResolveAmbiguousIntentTargetMultiInstance',
  'fdc3.ResolveAmbiguousContextTargetMultiInstance',
];
/** The suite's "All" pack has 83 tests at the pinned commit; then come the resolver tests. */
const EXPECTED = 83 + RESOLVER_TESTS.length;
/** The "All" pack takes about five minutes; some tests wait two on purpose. */
const PACK_TIMEOUT = 20 * 60_000;
const TEST_TIMEOUT = 2 * 60_000;
/** The conformance app has loaded, and not since the harness last reloaded it. */
const LOADED = "!window.__stale && typeof mocha === 'object' && document.readyState === 'complete'";

/** Makes `window.__finished` resolve with the results of the next `mocha.run()`. */
const COLLECT = `(() => {
  const results = [];
  const run = mocha.run.bind(mocha);
  window.__finished = new Promise((finish) => {
    mocha.run = (done) => {
      const runner = run(done);
      runner.on('pass', (test) => results.push({ test: test.fullTitle(), ok: true }));
      runner.on('fail', (test, error) =>
        results.push({ test: test.fullTitle(), ok: false, error: String(error?.message ?? error) }));
      runner.on('end', () => finish(results));
      return runner;
    };
  });
})()`;

/** @typedef {{ test: string, ok: boolean, error?: string }} Result */
/** @typedef {import('./devtools.mjs').Page} Page */

if (process.platform !== 'win32') {
  console.error('pnpm conformance needs WebView2, so it runs on Windows only for now.');
  process.exit(2);
}
// The same build CI uploads, so this tests the runtime as shipped.
run('pnpm', ['--filter', '@qordia/shell', 'tauri', 'build', '--debug', '--no-bundle'], '.');
buildSuite();
const suite = await serveSuite();
const desk = writeDesk(suite.origin);
const port = await freePort();
const runtime = launch(desk, port);
try {
  const results = await Promise.race([runAll(port), runtime.exited]);
  process.exitCode = report(results);
} catch (error) {
  // In CI the log goes with the runner, and it says why a window did not open.
  console.error(`The end of the runtime's log, ${LOG}:\n${logTail()}`);
  throw error;
} finally {
  runtime.stop();
  suite.close();
}

/**
 * Starts the runtime on `desk`, with its log in the conformance folder.
 * @param {string} desk
 * @param {number} port
 */
function launch(desk, port) {
  const args = `--remote-debugging-port=${String(port)}`;
  const env = { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: args, RUST_LOG: 'info' };
  if (process.env['GITHUB_ACTIONS']) {
    // The runner is an administrator, for whom WebView2 ignores the variable but not this policy.
    run('reg', ['add', WEBVIEW2_POLICY, '/v', 'qordia-shell.exe', '/d', args, '/f'], '.');
  }
  const child = spawn(RUNTIME, ['--manifest', desk], { env, stdio: ['ignore', 'pipe', 'pipe'] });
  const out = createWriteStream(LOG);
  child.stdout.pipe(out);
  child.stderr.pipe(out);
  /** @type {Promise<never>} */
  const exited = new Promise((_, reject) => {
    child.once('error', reject);
    child.once('exit', (code) => {
      // The runtime is single-instance: a second one hands its arguments over and quits.
      reject(new Error(`the runtime quit (${String(code)}); is another one running? See ${LOG}`));
    });
  });
  exited.catch(() => undefined);
  return {
    exited,
    stop: () => {
      child.removeAllListeners('exit');
      child.kill();
    },
  };
}

/**
 * Runs the "All" pack, then each resolver test.
 * @param {number} port
 * @returns {Promise<Result[]>}
 */
async function runAll(port) {
  const app = await page(port, CONFORMANCE_APP, 60_000);
  await until(app, LOADED, 30_000);
  const results = await runPack(app, '#testSuite', '#runButton', 'All', PACK_TIMEOUT);
  /** @type {Set<string>} */
  const answered = new Set();
  for (const test of RESOLVER_TESTS) {
    // The conformance app runs a pack only once per load.
    await evaluate(app, 'window.__stale = true; location.reload()');
    await until(app, LOADED, 30_000);
    const [ran] = await Promise.all([
      runPack(app, '#manualTests', '#manualTestsRunButton', test, TEST_TIMEOUT),
      pickFirst(port, answered),
    ]);
    results.push(...ran);
  }
  return results;
}

/**
 * Picks `option` in the conformance app's `select`, clicks `button`, and returns the results.
 * @param {Page} app
 * @param {string} select
 * @param {string} button
 * @param {string} option
 * @param {number} timeout
 * @returns {Promise<Result[]>}
 */
async function runPack(app, select, button, option, timeout) {
  await evaluate(app, COLLECT);
  const pick = `(() => {
    const menu = document.querySelector(${JSON.stringify(select)});
    menu.selectedIndex = [...menu.options].findIndex((o) => o.textContent === ${JSON.stringify(option)});
    if (menu.selectedIndex < 0) throw new Error('no test pack ' + ${JSON.stringify(option)});
    document.querySelector(${JSON.stringify(button)}).click();
  })()`;
  await evaluate(app, pick);
  const results = /** @type {Result[] | undefined} */ (
    await evaluate(app, 'window.__finished', timeout)
  );
  if (!Array.isArray(results)) {
    throw new Error(`the conformance app gave no results for ${option}`);
  }
  return results;
}

/**
 * Picks the first app offered in the next resolver window, as a user would.
 * @param {number} port
 * @param {Set<string>} answered the resolver pages already answered
 */
async function pickFirst(port, answered) {
  const resolver = await page(port, 'resolver', 30_000, answered);
  answered.add(resolver.id);
  await until(resolver, "document.querySelectorAll('button').length > 1", 10_000);
  // Click after answering, since the window closes on the click.
  await evaluate(resolver, "setTimeout(() => document.querySelector('button').click())");
}

/**
 * Prints the results, saves them, and returns the exit code.
 * @param {Result[]} results
 */
function report(results) {
  writeFileSync(`${DIR}/report.json`, JSON.stringify(results, null, 2));
  const failed = results.filter((result) => !result.ok);
  for (const { test, error } of failed) {
    console.error(`FAIL ${test}\n     ${error ?? ''}`);
  }
  const passed = results.length - failed.length;
  console.log(`FDC3 2.2 conformance: ${String(passed)} passed, ${String(failed.length)} failed.`);
  if (results.length !== EXPECTED) {
    console.error(`Expected ${String(EXPECTED)} tests to run, not ${String(results.length)}.`);
  }
  console.log('Not run: fdc3.ChannelChangedEvent, which needs a channel selector.');
  return failed.length === 0 && results.length === EXPECTED ? 0 : 1;
}

/** The last 40 lines of the runtime's log. */
function logTail() {
  try {
    return readFileSync(LOG, 'utf8').trimEnd().split('\n').slice(-40).join('\n');
  } catch {
    return '(the runtime wrote no log)';
  }
}

/** A port that was free a moment ago, for WebView2's DevTools protocol. */
async function freePort() {
  const server = createServer();
  const port = await listen(server);
  server.close();
  return port;
}
