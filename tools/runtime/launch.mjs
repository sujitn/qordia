// Builds the runtime as CI does, and runs it for a test with its DevTools open. Windows only: the
// tests drive the webviews over WebView2's DevTools protocol.
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import {
  existsSync,
  mkdirSync,
  openSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { createServer } from 'node:net';
import { setTimeout as sleep } from 'node:timers/promises';
import { join, resolve } from 'node:path';

import { poll } from './devtools.mjs';

/** The Tauri identifier of the runtime, which each desk's own one starts with. */
export const IDENTIFIER = 'dev.qordia.desktop';
/** Where the runtime keeps its logs, audit files and crash dumps, beside the desks' own folders. */
export const KEPT = join(process.env['LOCALAPPDATA'] ?? '', IDENTIFIER);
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
 * The folders where the runtime and WebView2 keep the files of the local desk `id`.
 * @param {string} id
 */
export function deskFolders(id) {
  const desk = `${IDENTIFIER}.${id}`;
  const roots = [process.env['LOCALAPPDATA'], process.env['APPDATA']];
  return roots.flatMap((root) =>
    root && readdirSync(root).includes(desk) ? [join(root, desk)] : [],
  );
}

/**
 * Deletes the files of the local desk `id`: its layouts, its state and what its pages stored, so it
 * starts as on a new computer.
 * @param {string} id
 */
export function forget(id) {
  for (const folder of deskFolders(id)) {
    rmSync(folder, { recursive: true, force: true, maxRetries: 5 });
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
  /** @type {Promise<number | null>} */
  const ended = new Promise((resolve, reject) => {
    child.once('error', reject);
    child.once('exit', resolve);
  });
  const exited = ended.then((code) => {
    // The runtime is single-instance: a second one hands its arguments over and quits.
    throw new Error(`the runtime quit (${String(code)}); is another one running? See ${log}`);
  });
  exited.catch(() => undefined);
  return {
    port,
    pid: child.pid ?? 0,
    /** Ends with its exit code once it ends. */
    ended,
    /** Fails once it ends. */
    exited,
    stop: async () => {
      child.removeAllListeners('exit');
      if (child.kill()) {
        // Until then, it has its files open.
        await once(child, 'exit');
      }
      await webViewQuit(desk);
    },
  };
}

/**
 * Waits until WebView2 has quit after the runtime on `desk`: until then, it has the desk's files
 * open, and changes some of them. It quits a while after its DevTools do.
 * @param {string} desk
 */
async function webViewQuit(desk) {
  /** @type {unknown} */
  const manifest = JSON.parse(readFileSync(desk, 'utf8'));
  const { id } = /** @type {{ platform: { id: string } }} */ (manifest).platform;
  // Each of its processes has the folder of the desk's profile in its command line.
  const profile = `\\${IDENTIFIER}.${id}\\EBWebView`;
  const running = `@(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $_.CommandLine -like '*${profile}*' }).Count`;
  const quit = () => Promise.resolve(powershell(running).trim() === '0' || undefined);
  await poll(quit, 20_000, 'WebView2 did not quit');
}

/**
 * Runs `test` against the runtime on `desk`, with the port of its DevTools and its process id. Then
 * ends the runtime, as a power cut would.
 * @template T
 * @param {string} desk
 * @param {string} log
 * @param {(port: number, pid: number) => Promise<T>} test
 * @param {Record<string, string>} [env]
 * @returns {Promise<T>}
 */
export async function drive(desk, log, test, env) {
  const runtime = await launch(desk, log, env);
  let failed = false;
  try {
    return await Promise.race([test(runtime.port, runtime.pid), runtime.exited]);
  } catch (error) {
    failed = true;
    printEnd(log);
    throw error;
  } finally {
    // Once the test has failed, why is what matters.
    await runtime.stop().catch((/** @type {unknown} */ error) => {
      if (!failed) throw error;
      console.error(error);
    });
  }
}

/**
 * Runs `before` against the runtime on `desk`, as `drive` does, then waits up to a minute for the
 * runtime to end by itself, as a crash ends it. Returns its exit code.
 * @param {string} desk
 * @param {string} log
 * @param {(port: number) => Promise<unknown>} before
 * @param {Record<string, string>} [env]
 * @returns {Promise<number | null>}
 */
export async function crashed(desk, log, before, env) {
  const runtime = await launch(desk, log, env);
  try {
    await Promise.race([before(runtime.port), runtime.exited]);
    // Not a reason to wait, once the runtime has ended.
    const late = sleep(60_000, undefined, { ref: false }).then(() => {
      throw new Error('the runtime did not end');
    });
    const code = await Promise.race([runtime.ended, late]);
    await webViewQuit(desk);
    return code;
  } catch (error) {
    printEnd(log);
    await runtime.stop();
    throw error;
  }
}

/**
 * Writes `policy` into `dir` as the machine policy of the run `name`, and returns what the
 * runtime's environment needs to read it.
 * @param {string} dir
 * @param {string} name
 * @param {object} policy
 */
export function testPolicy(dir, name, policy) {
  const file = resolve(dir, `${name}-policy.json`);
  writeFileSync(file, JSON.stringify(policy));
  return { QORDIA_TEST_POLICY: file };
}

/**
 * Waits for `ready` while `child`, named `name`, runs: if it exits first, fails at once, saying
 * `why`, rather than when `ready` gives up. Stops it when it fails.
 * @param {import('node:child_process').ChildProcess} child
 * @param {string} name
 * @param {() => Promise<unknown>} ready
 * @param {() => string} why
 */
export async function started(child, name, ready, why) {
  /** @type {Promise<never>} */
  const exited = new Promise((_, fail) => {
    child.once('error', fail);
    child.once('exit', (code) => {
      fail(new Error(`${name} quit (${String(code)}):\n${why()}`));
    });
  });
  exited.catch(() => undefined);
  try {
    await Promise.race([ready(), exited]);
  } catch (error) {
    child.kill();
    throw error;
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
 * Runs the PowerShell `script` in Windows PowerShell, and returns what it prints. It does not pass
 * on `PSModulePath`: under PowerShell 7, as in CI, that names 7's modules, which Windows PowerShell
 * would load in place of its own, and then it has no `Cert:` drive.
 * @param {string} script
 */
export function powershell(script) {
  const args = ['-NoProfile', '-NonInteractive', '-Command', script];
  const env = Object.fromEntries(
    Object.entries(process.env).filter(([name]) => name.toLowerCase() !== 'psmodulepath'),
  );
  return execFileSync('powershell', args, { encoding: 'utf8', env });
}

/**
 * Runs each of `stops` in turn as a test ends, even after one fails, and logs those that fail.
 * @param {(() => unknown)[]} stops
 */
export async function stopAll(stops) {
  for (const stop of stops) {
    try {
      await stop();
    } catch (error) {
      console.error('cannot stop what the test started:', error);
    }
  }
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

/**
 * The Python of the virtual environment in `dir`, which it makes if need be, with the packages
 * that the file `requirements` names, installed again when that file changes.
 * @param {string} dir
 * @param {string} requirements
 */
export function venv(dir, requirements) {
  const windows = process.platform === 'win32';
  const python = resolve(dir, windows ? 'Scripts/python.exe' : 'bin/python');
  const wanted = readFileSync(requirements, 'utf8');
  const installed = join(dir, 'requirements.txt');
  if (!existsSync(python)) {
    // Clears what CI's cache keeps of `target`, which is part of an environment without its Python.
    const create = ['-m', 'venv', '--clear', dir];
    execFileSync(windows ? 'python' : 'python3', create, { stdio: 'inherit' });
  } else if (existsSync(installed) && readFileSync(installed, 'utf8') === wanted) {
    return python;
  }
  const pip = ['-m', 'pip', 'install', '--quiet', '--disable-pip-version-check'];
  execFileSync(python, [...pip, '-r', requirements], { stdio: 'inherit' });
  writeFileSync(installed, wanted);
  return python;
}

/** A port that was free a moment ago. */
export async function freePort() {
  const server = createServer();
  const port = await listen(server);
  server.close();
  return port;
}
