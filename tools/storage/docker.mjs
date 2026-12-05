// Databases in Docker for `pnpm test:storage`, each on a free port of this computer, gone when the
// test ends.
import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';

import { poll } from '../runtime/devtools.mjs';

/** How long a database may take to start, in ms. */
const START = 120_000;

/**
 * Starts `image` with `env`, publishes its `port`, and waits until `ready` runs in it without
 * failing. Returns the address of the port, and how to stop it.
 * @param {string} image
 * @param {Record<string, string>} env
 * @param {number} port
 * @param {string[]} ready
 */
export async function container(image, env, port, ready) {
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
  ]);
  const stop = () => docker(['rm', '-f', name]);
  const [address = ''] = docker(['port', name, String(port)]).split(/\r?\n/);
  const answers = () => {
    try {
      docker(['exec', name, ...ready]);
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
  return { address, stop };
}

/** A random password for a database. */
export const password = () => randomBytes(16).toString('hex');

/** @param {string[]} args */
function docker(args) {
  return execFileSync('docker', args, {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  }).trim();
}
