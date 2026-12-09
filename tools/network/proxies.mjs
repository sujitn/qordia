// The proxies of `pnpm test:network`, on Python: mitmproxy, which wants a password and inspects TLS
// with a CA of its own, and `windows_proxy.py`, which signs the Windows user in. They run in a
// virtual environment under `target`, which the Python on the PATH makes the first time. Both send
// each name of their routes to a port on this computer.
import { spawn } from 'node:child_process';
import { X509Certificate } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';

import { poll } from '../runtime/devtools.mjs';
import { freePort, venv } from '../runtime/launch.mjs';

/** How long a proxy has to start, in ms. */
const STARTING = 60_000;

/**
 * A proxy: its URL for `HTTPS_PROXY`, each line it has printed, and what stops it.
 * @typedef {{ url: string, lines: string[], stop: () => void }} Proxy
 */

/**
 * mitmproxy, which keeps its CA in `dir`, and gives it in base64 DER, as `CustomCAs` takes it.
 * @param {string} dir
 * @param {Record<string, number>} routes
 * @returns {Promise<Proxy & { caDer: string }>}
 */
export async function serveInspector(dir, routes) {
  const port = String(await freePort());
  const mitmdump = 'from mitmproxy.tools.main import mitmdump; mitmdump()';
  const options = [`confdir=${dir}`, 'connection_strategy=lazy', 'upstream_cert=false'];
  const set = options.flatMap((option) => ['--set', option]);
  const args = [
    '-c',
    mitmdump,
    '--listen-host',
    '127.0.0.1',
    '-p',
    port,
    '--proxyauth',
    'user:pass',
  ];
  const script = ['-s', 'tools/network/route.py'];
  const started = start('mitmproxy', [...args, ...set, ...script], 'proxy listening', routes);
  const { lines, stop } = await started;
  const ca = new X509Certificate(readFileSync(join(dir, 'mitmproxy-ca-cert.pem')));
  const url = `http://user:pass@127.0.0.1:${port}`;
  return { url, lines, stop, caDer: ca.raw.toString('base64') };
}

/**
 * `windows_proxy.py`, which opens tunnels only for the Windows user.
 * @param {Record<string, number>} routes
 * @returns {Promise<Proxy>}
 */
export async function serveWindowsProxy(routes) {
  const port = String(await freePort());
  const args = ['tools/network/windows_proxy.py', port];
  const { lines, stop } = await start('the Windows proxy', args, 'listening', routes);
  return { url: `http://127.0.0.1:${port}`, lines, stop };
}

/**
 * Runs the proxy `name` in Python with `args` and `routes`, and waits until it prints a line with
 * `ready` in it.
 * @param {string} name
 * @param {string[]} args
 * @param {string} ready
 * @param {Record<string, number>} routes
 */
async function start(name, args, ready, routes) {
  const python = venv('target/network/venv', 'tools/network/requirements.txt');
  const QORDIA_TEST_ROUTES = Object.entries(routes)
    .map(([host, port]) => `${host}=${String(port)}`)
    .join(',');
  const child = spawn(python, args, {
    env: { ...process.env, PYTHONUNBUFFERED: '1', QORDIA_TEST_ROUTES },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const lines = /** @type {string[]} */ ([]);
  for (const input of [child.stdout, child.stderr]) {
    createInterface({ input }).on('line', (line) => lines.push(line));
  }
  /** @type {Promise<never>} */
  const exited = new Promise((_, fail) => {
    child.once('error', fail);
    child.once('exit', (code) => {
      fail(new Error(`${name} quit (${String(code)}):\n${lines.join('\n')}`));
    });
  });
  exited.catch(() => undefined);
  const seen = () => Promise.resolve(lines.some((line) => line.includes(ready)) || undefined);
  try {
    await Promise.race([poll(seen, STARTING, `${name} did not start`), exited]);
  } catch (error) {
    child.kill();
    throw error;
  }
  const stop = () => {
    child.removeAllListeners('exit');
    child.kill();
  };
  return { lines, stop };
}
