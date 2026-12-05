// Databases in Docker for `pnpm test:storage`, each on a free port of this computer, gone when the
// test ends.
import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';

import { poll } from '../runtime/devtools.mjs';

/** How long a database may take to start, in ms. */
const START = 120_000;

/**
 * A database in Docker.
 * @typedef {object} Image
 * @property {string} image
 * @property {Record<string, string>} env
 * @property {number} port Where it listens.
 * @property {string[]} [args] What it runs, if not what the image says.
 * @property {string[]} ready A command that runs in it without failing once it is ready.
 */

/**
 * Starts `image`, publishes its port, and waits until it is ready. Returns the address of the
 * port, how to run a command in it, and how to stop it.
 * @param {Image} image
 */
export async function container({ image, env, port, args = [], ready }) {
  const name = `qordia-storage-${randomBytes(4).toString('hex')}`;
  const settings = Object.entries(env).flatMap(([key, value]) => ['-e', `${key}=${value}`]);
  docker([
    'run',
    '-d',
    '--rm',
    '--name',
    name,
    ...settings,
    '-p',
    `127.0.0.1::${String(port)}`,
    image,
    ...args,
  ]);
  const stop = () => docker(['rm', '-f', name]);
  const exec = (/** @type {string[]} */ command) => docker(['exec', name, ...command]);
  const [address = ''] = docker(['port', name, String(port)]).split(/\r?\n/);
  const answers = () => {
    try {
      exec(ready);
      return Promise.resolve(true);
    } catch {
      return Promise.resolve(undefined);
    }
  };
  try {
    await poll(answers, START, `${image} was not ready`);
  } catch (error) {
    stop();
    throw error;
  }
  return { address, exec, stop };
}

/** A random password for a database, with the kinds of character that SQL Server asks for. */
export const password = () => `Qd-${randomBytes(16).toString('hex')}`;

/** @param {string[]} args */
function docker(args) {
  return execFileSync('docker', args, {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  }).trim();
}
