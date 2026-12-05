// The databases of the storage providers, in Docker, for tests on this computer.
import { container, password } from './docker.mjs';

/** The password of every database of this run, which only this computer can reach. */
export const SECRET = password();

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
export const DATABASES = [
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

/**
 * Starts the database of `database`, and returns the provider's settings for it, its address, and
 * how to stop it.
 * @param {Database} database
 */
export async function startDatabase({ image, setup, settings }) {
  const started = await container(image);
  try {
    if (setup) started.exec(setup);
    return { env: settings(started.address), address: started.address, stop: started.stop };
  } catch (error) {
    started.stop();
    throw error;
  }
}

/**
 * The provider of the package `name`, made from `env`.
 * @param {string} name
 * @param {Env} env
 */
export async function createProvider(name, env) {
  /** @type {unknown} */
  const found = await import(name);
  const module = /** @type {{ default: import('@qordia/storage-provider-kit').CreateProvider }} */ (
    found
  );
  return module.default(env);
}
