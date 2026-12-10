// A syslog server for `pnpm test:audit`, on a free port of 127.0.0.1. It takes messages over TCP,
// each framed by its length (RFC 6587), as the runtime sends them, and keeps the audit record that
// each one holds.
import { createServer } from 'node:net';

import { poll } from '../runtime/devtools.mjs';
import { listen } from '../runtime/launch.mjs';

/**
 * A syslog server.
 * @typedef {{
 *   port: number,
 *   connections: () => number,
 *   received: (count: number, timeout: number) => Promise<Record<string, unknown>[]>,
 *   close: () => void,
 * }} Syslog
 */

/**
 * Starts a syslog server.
 * @returns {Promise<Syslog>}
 */
export async function syslogServer() {
  /** @type {Buffer[][]} */
  const streams = [];
  const server = createServer((socket) => {
    /** @type {Buffer[]} */
    const chunks = [];
    streams.push(chunks);
    socket.on('data', (chunk) => chunks.push(chunk));
    socket.on('error', () => undefined);
  });
  const port = await listen(server);
  const records = () => streams.flatMap((chunks) => messages(Buffer.concat(chunks))).map(record);
  return {
    port,
    connections: () => streams.length,
    received: (count, timeout) => {
      const enough = () => {
        const got = records();
        return Promise.resolve(got.length >= count ? got : undefined);
      };
      return poll(enough, timeout, `syslog did not get ${String(count)} records`);
    },
    close: () => server.close(),
  };
}

/**
 * The messages in `bytes`, each after its length in bytes and a space. One not whole yet, at the
 * end, is left out.
 * @param {Buffer} bytes
 */
function messages(bytes) {
  /** @type {string[]} */
  const found = [];
  let at = 0;
  while (at < bytes.length) {
    const space = bytes.indexOf(0x20, at);
    const end = space + 1 + Number(bytes.toString('latin1', at, space));
    if (space < 0 || end > bytes.length) break;
    found.push(bytes.toString('utf8', space + 1, end));
    at = end;
  }
  return found;
}

/**
 * The audit record in a syslog `message`: what follows its header's seven fields (RFC 5424).
 * @param {string} message
 * @returns {Record<string, unknown>}
 */
function record(message) {
  /** @type {unknown} */
  const parsed = JSON.parse(message.split(' ').slice(7).join(' '));
  return /** @type {Record<string, unknown>} */ (parsed);
}
