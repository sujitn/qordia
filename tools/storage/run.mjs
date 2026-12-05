// `pnpm test:storage`: each provider against its real database, and the conformance suite against
// each storage service, on databases in Docker, with tokens of a sign-in provider on this computer.
// `node tools/storage/run.mjs @qordia/storage-s3` tests only the providers named.
import { deepEqual, equal } from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';

import { toSegment } from '@qordia/protocol/storage';
import { testIssuer } from '@qordia/storage-conformance';
import { checkProvider } from '@qordia/storage-provider-kit';

import { poll } from '../runtime/devtools.mjs';
import { freePort, run } from '../runtime/launch.mjs';
import { container, password } from './docker.mjs';

const AUDIENCE = 'qordia.state';
const TARGET = process.env['CARGO_TARGET_DIR'] ?? 'target';
const RUST = `${TARGET}/debug/qordia-state-server${process.platform === 'win32' ? '.exe' : ''}`;
const SERVER = 'packages/storage-server/dist/main.js';
/** How long a service may take to start, and to answer, in ms. */
const START = 60_000;
const ANSWER = 30_000;
/** The password of every database of this run, which only this computer can reach. */
const SECRET = password();

/** @typedef {{ name: string, url: string, stop: () => void }} Service */
/** @typedef {Record<string, string>} Env */

/**
 * A database for a provider: its image, a command to run in it once it is ready, and the settings
 * for it at an address. With `rust`, the Rust service shares it too.
 * @typedef {object} Database
 * @property {string} provider
 * @property {import('./docker.mjs').Image} image
 * @property {string[]} [setup]
 * @property {(address: string) => Env} settings
 * @property {boolean} [rust]
 */

const SQLCMD = ['/opt/mssql-tools18/bin/sqlcmd', '-C', '-U', 'sa', '-P', SECRET, '-Q'];

/** @type {Database[]} */
const DATABASES = [
  {
    provider: '@qordia/storage-postgres',
    image: {
      image: 'postgres:18-alpine',
      env: { POSTGRES_PASSWORD: SECRET },
      port: 5432,
      ready: ['pg_isready', '-U', 'postgres', '-h', '127.0.0.1'],
    },
    settings: (address) => {
      const url = `postgres://postgres:${SECRET}@${address}/postgres`;
      return { QORDIA_POSTGRES_URL: url, DATABASE_URL: url };
    },
    rust: true,
  },
  {
    provider: '@qordia/storage-sqlserver',
    image: {
      image: 'mcr.microsoft.com/mssql/server:2022-latest',
      env: { ACCEPT_EULA: 'Y', MSSQL_SA_PASSWORD: SECRET },
      port: 1433,
      ready: [...SQLCMD, 'SELECT 1'],
    },
    setup: [...SQLCMD, 'CREATE DATABASE qordia'],
    settings: (address) => ({
      QORDIA_SQLSERVER_CONNECTION: [
        `Server=${address.replace(/:(?=\d+$)/, ',')}`,
        'Database=qordia',
        'User Id=sa',
        `Password=${SECRET}`,
        'Encrypt=true',
        'TrustServerCertificate=true',
      ].join(';'),
    }),
  },
  {
    provider: '@qordia/storage-mongodb',
    image: {
      image: 'mongo:8',
      env: { MONGO_INITDB_ROOT_USERNAME: 'root', MONGO_INITDB_ROOT_PASSWORD: SECRET },
      port: 27017,
      ready: ['mongosh', '--quiet', '--eval', "db.adminCommand('ping')"],
    },
    settings: (address) => ({
      QORDIA_MONGODB_URL: `mongodb://root:${SECRET}@${address}/qordia?authSource=admin`,
    }),
  },
  {
    provider: '@qordia/storage-s3',
    image: {
      image: 'cgr.dev/chainguard/minio:latest',
      env: { MINIO_ROOT_USER: 'qordia', MINIO_ROOT_PASSWORD: SECRET },
      port: 9000,
      args: ['server', '/data'],
      ready: [
        'sh',
        '-c',
        `mc alias set local http://127.0.0.1:9000 qordia ${SECRET} && mc ready local`,
      ],
    },
    setup: ['mc', 'mb', 'local/qordia'],
    settings: (address) => ({
      QORDIA_S3_BUCKET: 'qordia',
      QORDIA_S3_ENDPOINT: `http://${address}`,
      AWS_REGION: 'us-east-1',
      AWS_ACCESS_KEY_ID: 'qordia',
      AWS_SECRET_ACCESS_KEY: SECRET,
    }),
  },
];

const named = process.argv.slice(2);
const chosen = DATABASES.filter(({ provider }) => named.length === 0 || named.includes(provider));
if (chosen.length === 0) throw new Error(`no provider is named ${named.join(' or ')}`);
if (chosen.some(({ rust }) => rust)) run('cargo', ['build', '-p', 'qordia-state-server'], '.');
const issuer = await testIssuer();
/** @type {string[]} */
const failures = [];
try {
  for (const database of chosen) {
    await report(`the tests on ${database.provider}`, () => test(database));
  }
} finally {
  await issuer.close();
}
console.log(
  failures.length === 0 ? '\nEverything passed.' : `\nFailed:\n  ${failures.join('\n  ')}`,
);
process.exitCode = failures.length === 0 ? 0 : 1;

/**
 * Runs `checkProvider` on the provider of `database`, then the suite on the Node service with it,
 * which loads it by name, and on the Rust service, which then shares the database, if it has one.
 * @param {Database} database
 */
async function test({ provider, image, setup, settings, rust }) {
  const database = await container(image);
  /** @type {Service[]} */
  const services = [];
  try {
    if (setup) database.exec(setup);
    const env = settings(database.address);
    await report(`checkProvider of ${provider}`, () => checkFrom(provider, env));
    const node = { QORDIA_STORAGE_PROVIDER: provider, ...env };
    services.push(await start(`the Node service on ${provider}`, process.execPath, [SERVER], node));
    if (rust) services.push(await start('the Rust service', RUST, [], env));
    for (const service of services) {
      await report(`conformance of ${service.name}`, () => conform(service));
    }
    const [a, b] = services;
    if (a && b) await report(`${a.name} and ${b.name} share a database`, () => shared(a, b));
  } finally {
    for (const service of services) {
      service.stop();
    }
    database.stop();
  }
}

/**
 * Runs `work`, and says whether it passed.
 * @param {string} name
 * @param {() => Promise<void>} work
 */
async function report(name, work) {
  try {
    await work();
    console.log(`pass  ${name}`);
  } catch (error) {
    console.log(`FAIL  ${name}\n      ${String(error)}`);
    failures.push(name);
  }
}

/**
 * Runs `checkProvider` on the provider package `name`, made from `env`.
 * @param {string} name
 * @param {Env} env
 */
async function checkFrom(name, env) {
  /** @type {unknown} */
  const found = await import(name);
  const module = /** @type {{ default: import('@qordia/storage-provider-kit').CreateProvider }} */ (
    found
  );
  await checkProvider(() => module.default(env));
}

/**
 * Starts the service `command` with `env` and the issuer's settings.
 * @param {string} name
 * @param {string} command
 * @param {string[]} args
 * @param {Env} env
 * @returns {Promise<Service>}
 */
async function start(name, command, args, env) {
  const listen = `127.0.0.1:${String(await freePort())}`;
  const settings = {
    QORDIA_ISSUER: issuer.issuer,
    QORDIA_AUDIENCE: AUDIENCE,
    QORDIA_LISTEN: listen,
  };
  const child = spawn(command, args, {
    env: { ...process.env, ...settings, ...env },
    stdio: ['ignore', 'ignore', 'inherit'],
  });
  const url = `http://${listen}`;
  const stop = () => {
    child.kill();
  };
  const answers = () =>
    fetch(`${url}/v1/capabilities`).then(
      ({ status }) => (status === 401 ? true : undefined),
      () => undefined,
    );
  try {
    await poll(answers, START, `${name} did not answer`);
  } catch (error) {
    stop();
    throw error;
  }
  return { name, url, stop };
}

/**
 * Runs the suite's CLI against `service`, which prints each check.
 * @param {Service} service
 */
async function conform(service) {
  const bad = await issuer.badTokens('alice', AUDIENCE);
  const tokens = {
    QORDIA_TOKEN: await issuer.token('alice', AUDIENCE),
    QORDIA_OTHER_TOKEN: await issuer.token('bob', AUDIENCE),
  };
  const args = ['--url', service.url, ...bad.flatMap((token) => ['--bad-token', token])];
  const cli = 'packages/storage-conformance/dist/cli.js';
  console.log(`\nConformance of ${service.name}:`);
  // Not spawnSync, which would keep the issuer in this process from answering.
  const suite = spawn(process.execPath, [cli, ...args], {
    env: { ...process.env, ...tokens },
    stdio: 'inherit',
  });
  await once(suite, 'exit');
  equal(suite.exitCode, 0, 'a check failed');
}

/**
 * Writes through `a`, then reads and replaces through `b`, and reads that through `a`.
 * @param {Service} a
 * @param {Service} b
 */
async function shared(a, b) {
  const authorization = `Bearer ${await issuer.token('carol', AUDIENCE)}`;
  const at = (/** @type {Service} */ { url }) =>
    `${url}/v1/${toSegment('shared')}/user/state/${toSegment('k')}`;
  /** @param {Service} service @param {Env} headers @param {unknown} value */
  const put = async (service, headers, value) => {
    const answer = await fetch(at(service), {
      method: 'PUT',
      headers: { authorization, ...headers },
      body: JSON.stringify({ revision: { at: 1, by: 'shared' }, value }),
      signal: AbortSignal.timeout(ANSWER),
    });
    equal(answer.status, 204, `${service.name} refused a write`);
    return answer.headers.get('etag');
  };
  /** @param {Service} service */
  const read = async (service) => {
    const answer = await fetch(at(service), {
      headers: { authorization },
      signal: AbortSignal.timeout(ANSWER),
    });
    const { value } = /** @type {{ value: unknown }} */ (await answer.json());
    return { etag: answer.headers.get('etag'), value };
  };
  const first = await put(a, { 'if-none-match': '*' }, 'first');
  deepEqual(await read(b), { etag: first, value: 'first' });
  const second = await put(b, { 'if-match': String(first) }, 'second');
  deepEqual(await read(a), { etag: second, value: 'second' });
}
