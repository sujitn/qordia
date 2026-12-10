// `pnpm test:sign-in`: signs in to a desk in the real runtime, as its user would, and checks that
// no refresh token reaches a page or the log. Windows only for now. See docs/security/auth.md.
import { deepEqual, equal, ok } from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import { auditRecords } from '../runtime/audit.mjs';
import { call, closed, evaluate, invoke, page, until } from '../runtime/devtools.mjs';
import { build, drive, forget, testApp, writeDesk } from '../runtime/launch.mjs';
import { record } from '../runtime/record.mjs';
import { SIGN_IN_PAGE, clickSignIn, serveSignIn } from './serve.mjs';
import { signIn } from './user.mjs';

const DIR = 'target/sign-in';
const LOG = `${DIR}/runtime.log`;
/** What a page has stored. */
const STORED = `indexedDB.databases().then((databases) => {
  if (databases.length > 0) throw new Error('a page has a database');
  return JSON.stringify([document.cookie, { ...localStorage }, { ...sessionStorage }]);
})`;

/** What this test does that the audit file records. */
const AUDITED = [
  'policy.applied',
  'manifest.loaded',
  'auth.signIn',
  'app.launched',
  'permission.denied',
  'auth.signOut',
  'app.closed',
];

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
forget('sign-in-test');
const { issuer, provider, env, close } = await serveSignIn(
  (url) => signIn(url, 'alice'),
  (user) => !gone.has(user),
);
provider.on('grant.success', ({ body }) => {
  issued.push(/** @type {{ refresh_token: string }} */ (body).refresh_token);
});
try {
  await drive(writeDesk(DIR, desk()), LOG, test, { ...env, QORDIA_LOG: 'trace' });
  console.log('Sign-in: all checks passed.');
} finally {
  close();
}

/** A desk with an app that has scopes, and one that has none. */
function desk() {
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
        ...testApp('trades'),
        permissions: ['auth.signOut'],
        auth: { scopes: ['openid', 'profile', 'trades.read', 'prices.read'] },
      },
      testApp('news'),
    ],
    workspaces: [{ id: 'all', title: 'All', apps: [{ appId: 'trades' }, { appId: 'news' }] }],
  };
}

/**
 * @param {number} port
 * @param {number} pid
 */
async function test(port, pid) {
  await clickSignIn(await open(port, SIGN_IN_PAGE));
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
  await page(port, SIGN_IN_PAGE, 10_000);
  gone.clear();
  await clickSignIn(await open(port, SIGN_IN_PAGE));
  await until(trades, `${invoke('get_user')}.then(() => true, () => false)`, 10_000);
  await call(trades, 'get_token', { scopes: ['prices.read'] });

  const stored = await Promise.all([trades, news].map((target) => evaluate(target, STORED)));
  await call(trades, 'sign_out');
  await closed(port, '//app-', 10_000);
  await page(port, SIGN_IN_PAGE, 10_000);
  ok(issued.length > 3, 'the provider replaced refresh tokens');
  const audit = auditRecords(pid);
  const types = new Set(audit.map((record) => record.type));
  for (const type of AUDITED) ok(types.has(type), `the audit file has no ${type}`);
  const seen = [readFileSync(LOG, 'utf8'), ...stored.map(String), ...records.map((got) => got())];
  seen.push(JSON.stringify(audit));
  ok(seen.join('\n').includes(String(token)), 'the records have what pages get');
  for (const secret of issued) {
    ok(!seen.some((text) => text.includes(secret)), `a refresh token got out: ${secret}`);
  }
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
