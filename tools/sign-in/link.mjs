// The second half of `pnpm test:sign-in`: a `qordia://auth` link, which starts the runtime anew,
// reaches the desk whose user is signing in. It uses the runtime the first half built.
import { equal, match } from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';

import { page, until } from '../runtime/devtools.mjs';
import { RUNTIME, drive } from '../runtime/launch.mjs';
import { SIGN_IN_PAGE, clickSignIn, serveSignIn } from './serve.mjs';

const DESK = 'target/sign-in/link.json';
const LOG = 'target/sign-in/link.log';

equal(follow('link-test.x'), 1, 'the desk is not running');
equal(follow('../link-test.x'), 1, 'that is no desk');

/** @type {(page: string) => void} */
let visit;
/** @type {Promise<string>} */
const visited = new Promise((resolve) => (visit = resolve));
const { issuer, env, close } = await serveSignIn((url) => {
  visit(url);
});
const desk = {
  platform: { id: 'link-test', name: 'Link test' },
  auth: { issuer, clientId: 'desk', redirectUri: 'qordia://auth' },
  apps: [],
};
writeFileSync(DESK, JSON.stringify(desk));
try {
  await drive(DESK, LOG, test, env);
  console.log('Sign-in links: all checks passed.');
} finally {
  close();
}

/** @param {number} port */
async function test(port) {
  const signIn = await page(port, SIGN_IN_PAGE, 30_000);
  await clickSignIn(signIn);
  const state = new URL(await visited).searchParams.get('state') ?? '';
  match(state, /^link-test\./);
  equal(follow('link-test.forged'), 0);
  equal(follow(state), 0);
  // The forged link would have ended the sign-in with its own error.
  const status = `document.querySelector('#status').textContent.endsWith(${JSON.stringify(state)})`;
  await until(signIn, status, 10_000);
}

/**
 * Opens the link of a sign-in that failed, as a browser does. Returns the exit code.
 * @param {string} state
 */
function follow(state) {
  const link = `qordia://auth?state=${state}&error=${state}`;
  return spawnSync(RUNTIME, [link], { timeout: 30_000 }).status;
}
