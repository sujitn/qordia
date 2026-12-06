// `pnpm conformance`: runs the FINOS FDC3 3.0 conformance suite against the Qordia runtime, in
// real windows, and fails unless every test runs and passes. Windows only for now: it drives the
// webviews over WebView2's DevTools protocol. See docs/conformance.md.
import { writeFileSync } from 'node:fs';

import { evaluate, page, until } from '../runtime/devtools.mjs';
import { build, drive, forget } from '../runtime/launch.mjs';
import { DIR, buildSuite, serveSuite, writeDesk } from './suite.mjs';

const CONFORMANCE_APP = '/apps/app/index.html';
/** The page of the intent resolver module, which the desk gets without a `modules` list. */
const RESOLVER = 'module-qordia-intent-resolver';
/** The choices the resolver shows. It clears them once the user answers. */
const CHOICES = '.q-pick-list button';
const LOG = `${DIR}/runtime.log`;
/** The manual tests a user answers in the resolver; the harness picks the first choice offered. */
const RESOLVER_TESTS = [
  'fdc3.ResolveAmbiguousIntentTarget',
  'fdc3.ResolveAmbiguousContextTarget',
  'fdc3.ResolveAmbiguousIntentTargetMultiInstance',
  'fdc3.ResolveAmbiguousContextTargetMultiInstance',
];
/** The suite's "All" pack has 132 tests at the pinned commit; then come the resolver tests. */
const EXPECTED = 132 + RESOLVER_TESTS.length;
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
/** @typedef {import('../runtime/devtools.mjs').Page} Page */

build();
buildSuite();
const suite = await serveSuite();
forget('fdc3-conformance');
try {
  process.exitCode = report(await drive(writeDesk(suite.origin), LOG, runAll));
} finally {
  suite.close();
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
  for (const test of RESOLVER_TESTS) {
    // The conformance app runs a pack only once per load.
    await evaluate(app, 'window.__stale = true; location.reload()');
    await until(app, LOADED, 30_000);
    const [ran] = await Promise.all([
      runPack(app, '#manualTests', '#manualTestsRunButton', test, TEST_TIMEOUT),
      pickFirst(port),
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
 * Picks the first choice the resolver module offers next, as a user would.
 * @param {number} port
 */
async function pickFirst(port) {
  const resolver = await page(port, RESOLVER, 30_000);
  await until(resolver, `document.querySelectorAll('${CHOICES}').length > 1`, 30_000);
  await evaluate(resolver, `document.querySelector('${CHOICES}').click()`);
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
  console.log(`FDC3 3.0 conformance: ${String(passed)} passed, ${String(failed.length)} failed.`);
  if (results.length !== EXPECTED) {
    console.error(`Expected ${String(EXPECTED)} tests to run, not ${String(results.length)}.`);
  }
  console.log('Not run: fdc3.ChannelChangedEvent, which needs a channel selector.');
  return failed.length === 0 && results.length === EXPECTED ? 0 : 1;
}
