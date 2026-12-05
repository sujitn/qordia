// Builds the runtime as CI does, and runs it for a test with its DevTools open. Windows only: the
// tests drive the webviews over WebView2's DevTools protocol.
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, openSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';

/** The runtime that `build` makes. */
export const RUNTIME = `${process.env['CARGO_TARGET_DIR'] ?? 'target'}/debug/qordia-shell.exe`;
const WEBVIEW2_POLICY =
  'HKLM\\Software\\Policies\\Microsoft\\Edge\\WebView2\\AdditionalBrowserArguments';

/** Builds the runtime CI uploads, so the tests run what ships. */
export function build() {
  if (process.platform !== 'win32') {
    console.error('This needs WebView2, so it runs on Windows only for now.');
    process.exit(2);
  }
  run('pnpm', ['--filter', '@qordia/shell', 'tauri', 'build', '--debug', '--no-bundle'], '.');
}

/**
 * Deletes the layouts and state of the local desk `id`, so it starts as on a new computer.
 * @param {string} id
 */
export function forget(id) {
  const database = `${process.env['LOCALAPPDATA'] ?? ''}/dev.qordia.desktop.${id}/state.db`;
  for (const suffix of ['', '-wal', '-shm']) {
    rmSync(`${database}${suffix}`, { force: true });
  }
}

/**
 * Starts the runtime on `desk`, with its log in the file `log`. Returns the port of its DevTools.
 * @param {string} desk
 * @param {string} log
 * @param {Record<string, string>} [env]
 */
async function launch(desk, log, env) {
  const port = await freePort();
  const args = `--remote-debugging-port=${String(port)}`;
  if (process.env['GITHUB_ACTIONS']) {
    // The runner is an administrator, for whom WebView2 ignores the variable but not this policy.
    run('reg', ['add', WEBVIEW2_POLICY, '/v', 'qordia-shell.exe', '/d', args, '/f'], '.');
  }
  const out = openSync(log, 'w');
  const child = spawn(RUNTIME, ['--manifest', desk], {
    env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: args, ...env },
    stdio: ['ignore', out, out],
  });
  /** @type {Promise<never>} */
  const exited = new Promise((_, reject) => {
    child.once('error', reject);
    child.once('exit', (code) => {
      // The runtime is single-instance: a second one hands its arguments over and quits.
      reject(new Error(`the runtime quit (${String(code)}); is another one running? See ${log}`));
    });
  });
  exited.catch(() => undefined);
  return {
    port,
    exited,
    stop: async () => {
      child.removeAllListeners('exit');
      if (child.kill()) {
        // Until then, it has its files open.
        await once(child, 'exit');
      }
    },
  };
}

/**
 * Runs `test` against the runtime on `desk`, with the port of its DevTools. Then ends the runtime, as
 * a power cut would.
 * @template T
 * @param {string} desk
 * @param {string} log
 * @param {(port: number) => Promise<T>} test
 * @param {Record<string, string>} [env]
 * @returns {Promise<T>}
 */
export async function drive(desk, log, test, env) {
  const runtime = await launch(desk, log, env);
  try {
    return await Promise.race([test(runtime.port), runtime.exited]);
  } catch (error) {
    printEnd(log);
    throw error;
  } finally {
    await runtime.stop();
  }
}

/**
 * The manifest entry of an app whose page `writeDesk` writes.
 * @param {string} appId
 */
export function testApp(appId) {
  return { appId, title: appId, type: 'web', details: { url: `${appId}/index.html` } };
}

/**
 * Writes `manifest` to the folder `dir`, with an empty page for each app, and returns its path.
 * @param {string} dir
 * @param {{ apps: { appId: string }[] }} manifest
 */
export function writeDesk(dir, manifest) {
  for (const { appId } of manifest.apps) {
    mkdirSync(`${dir}/${appId}`, { recursive: true });
    writeFileSync(`${dir}/${appId}/index.html`, '<!doctype html><title>Test</title>');
  }
  writeFileSync(`${dir}/qordia.json`, JSON.stringify(manifest));
  return `${dir}/qordia.json`;
}

/**
 * Prints the end of `log`, which in CI goes with the runner and says why a window did not open.
 * @param {string} log
 */
function printEnd(log) {
  const lines = readFileSync(log, 'utf8').trimEnd().split('\n').slice(-40);
  console.error(`The end of the runtime's log, ${log}:\n${lines.join('\n')}`);
}

/**
 * @param {string} command
 * @param {string[]} args
 * @param {string} cwd
 */
export function run(command, args, cwd) {
  // npm and pnpm are batch files on Windows, which only a shell runs. The arguments are fixed.
  const shell = command !== 'git' && process.platform === 'win32';
  execFileSync(command, args, { cwd, stdio: 'inherit', shell });
}

/**
 * Starts `server` on a free port of 127.0.0.1, and returns the port.
 * @param {import('node:net').Server} server
 * @returns {Promise<number>}
 */
export function listen(server) {
  return new Promise((ready, fail) => {
    server.once('error', fail);
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      if (typeof address === 'object' && address) {
        ready(address.port);
      } else {
        fail(new Error('the server has no port'));
      }
    });
  });
}

/** A port that was free a moment ago. */
export async function freePort() {
  const server = createServer();
  const port = await listen(server);
  server.close();
  return port;
}
