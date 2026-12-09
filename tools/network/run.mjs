// `pnpm test:network`: the desk on a bank's network (ADR 0012), in the real runtime. Its state
// service is behind a TLS front with a certificate from a CA that only the computer's policy
// (`CustomCAs`) trusts, and wants a client certificate, which the desk takes from the user's store
// (`ClientCertificateIssuers`). Without either setting, nothing reaches the service. Windows only.
import { deepEqual, ok } from 'node:assert/strict';
import { mkdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

import { MemoryProvider } from '@qordia/storage-provider-kit';

import { call, closed, openApp, page, poll } from '../runtime/devtools.mjs';
import { build, drive, forget, stopAll, testApp, writeDesk } from '../runtime/launch.mjs';
import { SIGN_IN_PAGE, clickSignIn, serveSignIn } from '../sign-in/serve.mjs';
import { signIn } from '../sign-in/user.mjs';
import { serveState } from '../state/service.mjs';
import { makeCertificates } from './certificates.mjs';
import { serveFront } from './front.mjs';

const DIR = 'target/network';
const LOG = `${DIR}/runtime.log`;
const POLICY = resolve(DIR, 'policy.json');
const ID = 'network-test';
/** How long a desk that cannot reach the service is given to try, in ms. */
const TRIED = 15_000;

build();
mkdirSync(DIR, { recursive: true });
const certificates = makeCertificates(DIR);
/**
 * What to stop at the end, the last started first.
 * @type {(() => unknown)[]}
 */
const stops = [certificates.remove];
try {
  const signing = await serveSignIn((url) => signIn(url, 'alice'));
  stops.unshift(signing.close);
  const service = await serveState(new MemoryProvider(), signing.issuer);
  stops.unshift(() => {
    service.close();
  });
  const front = await serveFront(certificates, service.url);
  stops.unshift(front.close);
  const desk = writeDesk(DIR, manifest(front.url, signing.issuer));
  /**
   * Runs the desk with `policy` as the computer's, and saves `value` to the service.
   * @param {object} policy
   * @param {string} value
   * @param {(port: number) => Promise<void>} [after]
   */
  const save = async (policy, value, after) => {
    writeFileSync(POLICY, JSON.stringify(policy));
    forget(ID);
    const env = { ...signing.env, QORDIA_TEST_POLICY: POLICY };
    await drive(
      desk,
      LOG,
      async (port) => {
        await clickSignIn(await page(port, SIGN_IN_PAGE, 60_000));
        const chart = await openApp(port, 'app-chart');
        await call(chart, 'set_state', { key: 'probe', value });
        await after?.(port);
        // So that the next run signs in again.
        await call(chart, 'sign_out');
        await closed(port, '//app-', 10_000);
      },
      env,
    );
  };
  /** Waits until the front refuses the desk, which tries to save as soon as it can. */
  const refused = async () => {
    front.refused.length = 0;
    const seen = () => Promise.resolve(front.refused.length > 0 || undefined);
    await poll(seen, TRIED, 'the desk did not try to reach the service');
  };
  const trusted = [certificates.caDer];
  const issuers = [certificates.caName];

  await save({ CustomCAs: trusted, ClientCertificateIssuers: issuers }, 'mtls', () =>
    service.arrives('"mtls"'),
  );
  // The CA's certificate is in the store too, with its key, and expires last: it is not one.
  deepEqual(new Set(front.clients), new Set([certificates.clientName]));
  console.log('A client certificate from the store: passed.');

  await save({ CustomCAs: trusted }, 'no-client-certificate', refused);
  ok(
    !(await service.has('"no-client-certificate"')),
    'the front let a desk in without a certificate',
  );
  console.log(`Without ClientCertificateIssuers, refused: passed (${reason(front.refused)}).`);

  await save({ ClientCertificateIssuers: issuers }, 'no-ca', refused);
  ok(!(await service.has('"no-ca"')), 'the desk trusted a CA it was not given');
  console.log(`Without CustomCAs, refused: passed (${reason(front.refused)}).`);
  console.log('Network: all checks passed.');
} finally {
  await stopAll(stops);
}

/**
 * The reason OpenSSL gives for the first refusal, such as `tlsv1 alert unknown ca`.
 * @param {string[]} refused
 */
function reason(refused) {
  return refused[0]?.split(':')[5] ?? '';
}

/**
 * The manifest of the desk, with one app, whose user signs in at `issuer`, with its state service at
 * `url`.
 * @param {string} url
 * @param {string} issuer
 */
function manifest(url, issuer) {
  return {
    platform: { id: ID, name: 'Network test', startWorkspace: 'all' },
    auth: { issuer, clientId: 'desk', scopes: ['profile', 'state'] },
    apps: [{ ...testApp('chart'), permissions: ['auth.signOut'] }],
    workspaces: [{ id: 'all', title: 'All', apps: [{ appId: 'chart' }] }],
    state: { remote: { url, scopes: ['state'] } },
  };
}
