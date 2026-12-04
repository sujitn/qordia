// `pnpm test:sign-in`: signs in to a desk in the real runtime, as its user would, and checks that
// no refresh token reaches a page or the log. Windows only for now. See docs/security/auth.md.
import { deepEqual, equal, ok } from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { text } from 'node:stream/consumers';

import { call, closed, evaluate, invoke, page, until } from '../runtime/devtools.mjs';
import { build, drive, listen, writeDesk } from '../runtime/launch.mjs';
import { createProvider } from './provider.mjs';
import { record } from './record.mjs';
import { signIn } from './user.mjs';

const DIR = 'target/sign-in';
const LOG = `${DIR}/runtime.log`;
const LAUNCHER = 'tauri.localhost';
/** What a page has stored. */
const STORED = `indexedDB.databases().then((databases) => {
  if (databases.length > 0) throw new Error('a page has a database');
  return JSON.stringify([document.cookie, { ...localStorage }, { ...sessionStorage }]);
})`;

/** @typedef {import('../runtime/devtools.mjs').Page} Page */

/** Every refresh token the provider gave out, and the users it no longer knows. */
/** @type {string[]} */
const issued = [];
/** @type {Set<string>} */
const gone = new Set();
/** What each page got from the runtime. */
/** @type {(() => string)[]} */
const records = [];

build();
const idp = createServer();
const issuer = `http://127.0.0.1:${String(await listen(idp))}`;
const provider = createProvider(issuer, (user) => !gone.has(user));
provider.on('grant.success', ({ body }) => {
  issued.push(/** @type {{ refresh_token: string }} */ (body).refresh_token);
});
idp.on('request', (request, response) => void provider.callback()(request, response));
const browser = createServer((request, response) => {
  text(request)
    .then((url) => signIn(url, 'alice'))
    .catch(console.error);
  response.end();
});
const QORDIA_TEST_BROWSER = `http://127.0.0.1:${String(await listen(browser))}`;
try {
  await drive(writeDesk(DIR, desk()), LOG, test, { QORDIA_TEST_BROWSER, QORDIA_LOG: 'trace' });
  console.log('Sign-in: all checks passed.');
} finally {
  idp.close();
  browser.close();
}

/** A desk with an app that has scopes, and one that has none. */
function desk() {
  const app = (/** @type {string} */ appId) => ({
    appId,
    title: appId,
    type: 'web',
    details: { url: `${appId}/index.html` },
  });
  return {
    platform: { id: 'sign-in-test', name: 'Sign-in test', startWorkspace: 'all' },
    auth: {
      issuer,
      clientId: 'desk',
      scopes: ['profile', 'trades.read', 'prices.read'],
      session: { maxMinutes: 600 },
    },
    apps: [
      {
        ...app('trades'),
        permissions: ['auth.signOut'],
        auth: { scopes: ['openid', 'profile', 'trades.read', 'prices.read'] },
      },
      app('news'),
    ],
    workspaces: [{ id: 'all', title: 'All', apps: [{ appId: 'trades' }, { appId: 'news' }] }],
  };
}

/** @param {number} port */
async function test(port) {
  await clickSignIn(port);
  const trades = await open(port, 'app-trades');
  const news = await open(port, 'app-news');

  const token = await call(trades, 'get_token', { scopes: ['trades.read'] });
  const me = await fetch(`${issuer}/me`, { headers: { authorization: `Bearer ${String(token)}` } });
  equal(me.status, 200);
  deepEqual(await call(trades, 'get_user'), { id: 'alice', name: 'Test user alice' });
  equal(await refusal(trades, ['admin']), 'permission_denied');
  equal(await refusal(news, ['trades.read']), 'permission_denied');

  gone.add('alice');
  equal(await refusal(trades, ['prices.read']), 'unauthenticated');
  await page(port, LAUNCHER, 10_000);
  gone.clear();
  await clickSignIn(port);
  await until(trades, `${invoke('get_user')}.then(() => true, () => false)`, 10_000);
  await call(trades, 'get_token', { scopes: ['prices.read'] });

  const stored = await Promise.all([trades, news].map((target) => evaluate(target, STORED)));
  await call(trades, 'sign_out');
  await closed(port, '//app-', 10_000);
  await page(port, LAUNCHER, 10_000);
  ok(issued.length > 3, 'the provider replaced refresh tokens');
  const seen = [readFileSync(LOG, 'utf8'), ...stored.map(String), ...records.map((got) => got())];
  ok(seen.join('\n').includes(String(token)), 'the records have what pages get');
  for (const secret of issued) {
    ok(!seen.some((text) => text.includes(secret)), `a refresh token got out: ${secret}`);
  }
}

/**
 * Waits for the launcher to ask the user to sign in, and does.
 * @param {number} port
 */
async function clickSignIn(port) {
  const launcher = await open(port, LAUNCHER);
  await until(launcher, "document.querySelector('button')?.textContent === 'Sign in'", 10_000);
  await evaluate(launcher, "document.querySelector('button').click()");
}

/**
 * @param {number} port
 * @param {string} part
 */
async function open(port, part) {
  const target = await page(port, part, 30_000);
  records.push(await record(target));
  await until(target, "document.readyState === 'complete'", 10_000);
  return target;
}

/**
 * The code of the error the page's app gets when it asks for a token good for `scopes`.
 * @param {Page} target
 * @param {string[]} scopes
 */
function refusal(target, scopes) {
  const ask = invoke('get_token', { scopes });
  return evaluate(target, `${ask}.then(() => 'a token', (error) => error.code)`);
}
