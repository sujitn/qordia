#!/usr/bin/env node
// `qordia-storage-server`: the storage service, with its settings from the environment. See
// docs/storage-server.md.
import { readFileSync } from 'node:fs';

import { loadProvider } from './load';
import { createStorageServer } from './server';

/** How long the server waits for its requests when it is told to stop, in ms. */
const DRAIN = 10_000;

function fail(why: string): never {
  console.error(why);
  process.exit(2);
}

function setting(name: string): string {
  const value = process.env[name];
  return value === undefined || value === '' ? fail(`${name} is not set`) : value;
}

/** The host and port in `listen`, such as `127.0.0.1:8787` or `[::]:8787`. */
function address(listen: string) {
  let url: URL | undefined;
  try {
    // Of no scheme with a default port, which `URL` would leave out.
    url = new URL(`tcp://${listen}`);
  } catch {
    url = undefined;
  }
  if (!url?.hostname || !url.port) fail(`QORDIA_LISTEN is no host and port: ${listen}`);
  return { host: url.hostname.replace(/^\[|\]$/g, ''), port: Number(url.port) };
}

/** The certificate and key to serve HTTPS with, if both are set. */
function tls() {
  const [cert, key] = [process.env['QORDIA_TLS_CERT'], process.env['QORDIA_TLS_KEY']];
  if (!cert && !key) return {};
  if (!cert || !key) fail('QORDIA_TLS_CERT and QORDIA_TLS_KEY go together');
  return { tls: { cert: readFileSync(cert, 'utf8'), key: readFileSync(key, 'utf8') } };
}

const provider = await loadProvider(setting('QORDIA_STORAGE_PROVIDER'), process.env);
const server = createStorageServer({
  provider,
  issuer: setting('QORDIA_ISSUER'),
  audience: setting('QORDIA_AUDIENCE'),
  ...(process.env['QORDIA_JWKS_URL'] ? { keys: process.env['QORDIA_JWKS_URL'] } : {}),
  ...tls(),
});
const listen = process.env['QORDIA_LISTEN'] ?? '127.0.0.1:8787';
const { host, port } = address(listen);
server.listen(port, host, () => {
  console.error(`listening on ${listen}`);
});
// Requests under way finish. Streams of changes never do, so they end after a while, and their desks
// connect again, to another replica.
for (const signal of ['SIGINT', 'SIGTERM'] as const) {
  process.once(signal, () => {
    server.close(() => void provider.close());
    server.closeIdleConnections();
    setTimeout(() => {
      server.closeAllConnections();
    }, DRAIN).unref();
  });
}
