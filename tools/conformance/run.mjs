// `pnpm conformance`: runs the FINOS FDC3 3.0 conformance suite against the Qordia runtime, in
// real windows, and fails unless every test runs and passes. Windows only for now: it drives the
// webviews over WebView2's DevTools protocol. See docs/conformance.md.
import { writeFileSync } from 'node:fs';

import { evaluate, page, until } from '../runtime/devtools.mjs';
import { build, launch, printEnd } from '../runtime/launch.mjs';
import { DIR, buildSuite, serveSuite, writeDesk } from './suite.mjs';

const CONFORMANCE_APP = '/apps/app/index.html';
const LOG = `${DIR}/runtime.log`;
/** The manual tests a user answers in the resolver; the harness picks the first app offered. */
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
const runtime = await launch(writeDesk(suite.origin), LOG);
try {
  const results = await Promise.race([runAll(runtime.port), runtime.exited]);
  process.exitCode = report(results);
} catch (error) {
  printEnd(LOG);
  throw error;
} finally {
  runtime.stop();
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
  console.log(`FDC3 3.0 conformance: ${String(passed)} passed, ${String(failed.length)} failed.`);
  if (results.length !== EXPECTED) {
    console.error(`Expected ${String(EXPECTED)} tests to run, not ${String(results.length)}.`);
  }
  console.log('Not run: fdc3.ChannelChangedEvent, which needs a channel selector.');
  return failed.length === 0 && results.length === EXPECTED ? 0 : 1;
}
