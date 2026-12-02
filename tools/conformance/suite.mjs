// The FINOS FDC3 2.2 conformance suite: fetched from the FDC3 repository, built with its own
// build script, served on localhost, and listed in a desk manifest for the runtime.
import { execFileSync } from 'node:child_process';
import {
  createReadStream,
  existsSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { createServer } from 'node:http';
import { extname, resolve, sep } from 'node:path';

/** FDC3 v2.2.3, whose `toolbox/fdc3-conformance` tests FDC3 2.2. */
const FDC3_REPO = 'https://github.com/finos/FDC3';
const FDC3_COMMIT = '0d71e7fb1b7a0f660c3efa7ba3ed20562673de40';
/** The suite has no lockfile, so npm takes its dependencies as they were at its release. */
const RELEASED = '2026-05-15';

export const DIR = 'target/conformance';
const CHECKOUT = `${DIR}/fdc3`;
const SUITE = `${CHECKOUT}/toolbox/fdc3-conformance`;
/** Where the suite's app directory says its apps are. The harness serves them itself. */
const PUBLISHED = 'https://fdc3.finos.org/toolbox/fdc3-conformance/';

/** Fetches the suite at the pinned commit, installs its dependencies once, and builds it. */
export function buildSuite() {
  if (!existsSync(`${CHECKOUT}/.git`)) {
    run('git', ['init', '--quiet', CHECKOUT], '.');
    // The suite's tsconfig extends the repository's root one.
    const paths = ['/toolbox/fdc3-conformance/', '/tsconfig.root.json'];
    run('git', ['sparse-checkout', 'set', '--no-cone', ...paths], CHECKOUT);
  }
  if (head() !== FDC3_COMMIT) {
    const fetch = ['fetch', '--quiet', '--depth=1', '--filter=blob:none', FDC3_REPO, FDC3_COMMIT];
    run('git', fetch, CHECKOUT);
    run('git', ['checkout', '--quiet', '--force', 'FETCH_HEAD'], CHECKOUT);
    rmSync(`${SUITE}/node_modules`, { recursive: true, force: true });
  }
  if (!existsSync(`${SUITE}/node_modules`)) {
    const install = ['install', '--ignore-scripts', '--no-audit', '--no-fund'];
    run('npm', [...install, `--before=${RELEASED}`], SUITE);
  }
  run('npm', ['run', 'build'], SUITE);
}

/** @returns {string} */
function head() {
  try {
    return execFileSync('git', ['rev-parse', 'HEAD'], { cwd: CHECKOUT, encoding: 'utf8' }).trim();
  } catch {
    return '';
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

/** @typedef {{ applications: Record<string, unknown>[] }} Directory */

/**
 * Writes the desk manifest for the suite's apps, served at `origin`, and returns its path. The
 * apps are the suite's own AppD records with two changes: their URLs point at `origin`, and an
 * app with no `title` takes its `name`, since a desk needs one.
 * @param {string} origin
 */
export function writeDesk(origin) {
  const directory = readFileSync(`${SUITE}/static/directories/website-conformance.json`, 'utf8');
  const local = directory.replaceAll(PUBLISHED, `${origin}/`);
  /** @type {unknown} */
  const parsed = JSON.parse(local);
  const { applications } = /** @type {Directory} */ (parsed);
  const apps = applications.map((app) => ({ title: app['name'], ...app }));
  const desk = {
    platform: { id: 'fdc3-conformance', name: 'FDC3 Conformance', startWorkspace: 'conformance' },
    apps,
    workspaces: [{ id: 'conformance', title: 'Conformance', apps: [{ appId: 'Conformance1' }] }],
  };
  const path = `${DIR}/qordia.json`;
  writeFileSync(path, JSON.stringify(desk, null, 2));
  return path;
}

/** @type {Record<string, string>} */
const TYPES = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.json': 'application/json',
  '.map': 'application/json',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
};

/**
 * Serves the built suite on a free port of 127.0.0.1.
 * @returns {Promise<{ origin: string, close: () => void }>}
 */
export async function serveSuite() {
  const root = resolve(SUITE, 'dist');
  const server = createServer((request, response) => {
    const path = within(root, request.url ?? '/');
    if (path === undefined || !existsSync(path) || !statSync(path).isFile()) {
      response.writeHead(404).end();
      return;
    }
    const type = TYPES[extname(path)] ?? 'application/octet-stream';
    response.writeHead(200, { 'content-type': type, 'cache-control': 'no-store' });
    createReadStream(path).pipe(response);
  });
  const port = await listen(server);
  return { origin: `http://127.0.0.1:${String(port)}`, close: () => server.close() };
}

/**
 * The file under `root` that a request for `url` names, or nothing for a path outside it.
 * @param {string} root
 * @param {string} url
 */
function within(root, url) {
  try {
    const { pathname } = new URL(url, 'http://127.0.0.1');
    const path = resolve(root, `.${decodeURIComponent(pathname)}`);
    return path.startsWith(root + sep) ? path : undefined;
  } catch {
    // A malformed escape.
    return undefined;
  }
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
