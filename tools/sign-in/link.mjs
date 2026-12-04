// The second half of `pnpm test:sign-in`: a `qordia://auth` link, which starts the runtime anew,
// reaches the desk whose user is signing in. It uses the runtime the first half built.
import { equal, match } from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { text } from 'node:stream/consumers';

import { evaluate, page, until } from '../runtime/devtools.mjs';
import { RUNTIME, launch, listen, printEnd } from '../runtime/launch.mjs';
import { createProvider } from './provider.mjs';

const DESK = 'target/sign-in/link.json';
const LOG = 'target/sign-in/link.log';

equal(follow('link-test.x'), 1, 'the desk is not running');
equal(follow('../link-test.x'), 1, 'that is no desk');

const idp = createServer();
const issuer = `http://127.0.0.1:${String(await listen(idp))}`;
const provider = createProvider(issuer);
idp.on('request', (request, response) => void provider.callback()(request, response));
/** @type {(page: string) => void} */
let visit;
/** @type {Promise<string>} */
const visited = new Promise((resolve) => (visit = resolve));
const browser = createServer((request, response) => {
  text(request).then(visit).catch(console.error);
  response.end();
});
const QORDIA_TEST_BROWSER = `http://127.0.0.1:${String(await listen(browser))}`;
const desk = {
  platform: { id: 'link-test', name: 'Link test' },
  auth: { issuer, clientId: 'desk', redirectUri: 'qordia://auth' },
  apps: [],
};
writeFileSync(DESK, JSON.stringify(desk));
const runtime = await launch(DESK, LOG, { QORDIA_TEST_BROWSER });
try {
  await Promise.race([test(runtime.port), runtime.exited]);
  console.log('Sign-in links: all checks passed.');
} catch (error) {
  printEnd(LOG);
  throw error;
} finally {
  runtime.stop();
  idp.close();
  browser.close();
}

/** @param {number} port */
async function test(port) {
  const launcher = await page(port, 'tauri.localhost', 30_000);
  await until(launcher, "document.querySelector('button')?.textContent === 'Sign in'", 10_000);
  await evaluate(launcher, "document.querySelector('button').click()");
  const state = new URL(await visited).searchParams.get('state') ?? '';
  match(state, /^link-test\./);
  equal(follow('link-test.forged'), 0);
  equal(follow(state), 0);
  // The forged link would have ended the sign-in with its own error.
  const status = `document.querySelector('#status').textContent.endsWith(${JSON.stringify(state)})`;
  await until(launcher, status, 10_000);
}

/**
 * Opens the link of a sign-in that failed, as a browser does. Returns the exit code.
 * @param {string} state
 */
function follow(state) {
  const link = `qordia://auth?state=${state}&error=${state}`;
  return spawnSync(RUNTIME, [link], { timeout: 30_000 }).status;
}
