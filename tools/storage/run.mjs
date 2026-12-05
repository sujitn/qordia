// `pnpm test:storage`: the conformance suite against each storage service, on a real database in
// Docker, with tokens of a sign-in provider on this computer.
import { spawn } from 'node:child_process';
import { once } from 'node:events';

import { testIssuer } from '@qordia/storage-conformance';

import { poll } from '../runtime/devtools.mjs';
import { freePort, run } from '../runtime/launch.mjs';
import { container, password } from './docker.mjs';

const AUDIENCE = 'qordia.state';
const TARGET = process.env['CARGO_TARGET_DIR'] ?? 'target';
const EXE = process.platform === 'win32' ? '.exe' : '';
/** How long a service may take to start, in ms. */
const START = 60_000;

run('cargo', ['build', '-p', 'qordia-state-server'], '.');
const issuer = await testIssuer();
let failed = false;
try {
  failed = (await rust()) || failed;
  const server = 'packages/storage-server/dist/main.js';
  const memory = { QORDIA_STORAGE_PROVIDER: 'memory' };
  failed =
    (await serve('the Node service in memory', process.execPath, [server], memory)) || failed;
} finally {
  await issuer.close();
}
process.exitCode = failed ? 1 : 0;

/** The Rust reference service on Postgres. Returns whether it failed. */
async function rust() {
  const secret = password();
  const env = { POSTGRES_PASSWORD: secret };
  const ready = ['pg_isready', '-U', 'postgres', '-h', '127.0.0.1'];
  const database = await container('postgres:18-alpine', env, 5432, ready);
  try {
    return await serve('the Rust service', `${TARGET}/debug/qordia-state-server${EXE}`, [], {
      DATABASE_URL: `postgres://postgres:${secret}@${database.address}/postgres`,
    });
  } finally {
    database.stop();
  }
}

/**
 * Starts the service `command` with `env` and the issuer's settings, runs the suite against it, and
 * stops it. Returns whether the suite failed.
 * @param {string} name
 * @param {string} command
 * @param {string[]} args
 * @param {Record<string, string>} env
 */
async function serve(name, command, args, env) {
  const listen = `127.0.0.1:${String(await freePort())}`;
  const settings = {
    QORDIA_ISSUER: issuer.issuer,
    QORDIA_AUDIENCE: AUDIENCE,
    QORDIA_LISTEN: listen,
  };
  const service = spawn(command, args, {
    env: { ...process.env, ...settings, ...env },
    stdio: ['ignore', 'ignore', 'inherit'],
  });
  try {
    const url = `http://${listen}`;
    await started(url);
    console.log(`\nConformance of ${name}:`);
    return await conform(url);
  } finally {
    service.kill();
  }
}

/** @param {string} url */
async function started(url) {
  const answers = () =>
    fetch(`${url}/v1/capabilities`).then(
      ({ status }) => (status === 401 ? true : undefined),
      () => undefined,
    );
  await poll(answers, START, `${url} did not answer`);
}

/**
 * Runs the suite's CLI against `url`. Returns whether it failed.
 * @param {string} url
 */
async function conform(url) {
  const bad = await issuer.badTokens('alice', AUDIENCE);
  const tokens = {
    QORDIA_TOKEN: await issuer.token('alice', AUDIENCE),
    QORDIA_OTHER_TOKEN: await issuer.token('bob', AUDIENCE),
  };
  const args = ['--url', url, ...bad.flatMap((token) => ['--bad-token', token])];
  const cli = 'packages/storage-conformance/dist/cli.js';
  // Not spawnSync, which would keep the issuer in this process from answering.
  const suite = spawn(process.execPath, [cli, ...args], {
    env: { ...process.env, ...tokens },
    stdio: 'inherit',
  });
  await once(suite, 'exit');
  return suite.exitCode !== 0;
}
