// `@qordia/storage-server` for tests of desks, behind a proxy that records each request, with the
// desk and key in its path decoded, and the status of its answer. While `down`, the proxy refuses
// every request and ends the streams of changes that it was passing on.
import { createServer, request as forward } from 'node:http';
import { text } from 'node:stream/consumers';

import { fromSegment } from '@qordia/protocol/storage';
import { createStorageServer } from '@qordia/storage-server';

import { poll } from '../runtime/devtools.mjs';
import { listen } from '../runtime/launch.mjs';
import { AUDIENCE } from '../sign-in/provider.mjs';

/**
 * A request, with the desk and key in `path` decoded, and the status of its answer. `text` has all
 * of it, headers and body too.
 * @typedef {{
 *   method: string,
 *   url: string,
 *   path: string,
 *   authorization: string,
 *   text: string,
 *   status: number,
 * }} Sent
 */

/**
 * A path with the desk and key that are in base64url decoded, where they are.
 * @param {string} url
 */
function decoded(url) {
  const [pathname = ''] = url.split('?');
  const [empty, version, desk = '', scope, kind, key] = pathname.split('/');
  const parts = [empty, version, fromSegment(desk) ?? desk, scope, kind];
  if (key !== undefined) parts.push(fromSegment(key) ?? key);
  return parts.filter((part) => part !== undefined).join('/');
}

class StateService {
  /** @type {Sent[]} */
  requests = [];
  /**
   * What the proxy does with each request before it passes it on.
   * @type {((sent: Sent) => Promise<void>) | undefined}
   */
  before;
  /**
   * The first error of the proxy, such as of `before`.
   * @type {Error | undefined}
   */
  failure;
  #down = false;
  /** How to end each answer that the proxy is passing on. */
  #open = new Set(/** @type {(() => void)[]} */ ([]));

  /**
   * @param {import('@qordia/storage-provider-kit').StorageProvider} provider
   * @param {import('node:http').Server} server
   * @param {string} direct its URL
   */
  constructor(provider, server, direct) {
    this.provider = provider;
    this.server = server;
    this.direct = direct;
    this.proxy = createServer((request, response) => {
      this.#pass(request, response).catch((/** @type {unknown} */ error) => {
        this.failure ??= error instanceof Error ? error : new Error(String(error));
        response.destroy();
      });
    });
  }

  /** @param {boolean} value */
  set down(value) {
    this.#down = value;
    for (const end of value ? [...this.#open] : []) end();
  }

  /**
   * Whether a document of the service has `value` in it.
   * @param {string} value
   */
  async has(value) {
    for await (const { document } of this.#documents()) {
      if (document.includes(value)) return true;
    }
    return false;
  }

  /**
   * Waits until a document of the service has `value` in it.
   * @param {string} value
   * @param {number} [timeout] in ms
   */
  async arrives(value, timeout = 30_000) {
    const check = async () => (await this.has(value)) || undefined;
    await poll(check, timeout, `${value} did not reach the service`);
  }

  /** Removes every document of the service, and forgets the requests, as when it started. */
  async clear() {
    for await (const { namespace, key, etag } of this.#documents()) {
      if ((await this.provider.delete(namespace, key, etag)) !== 'deleted') {
        throw new Error(`cannot remove ${key}`);
      }
    }
    this.requests.length = 0;
    this.before = undefined;
    this.failure = undefined;
    this.down = false;
  }

  /** Each document of the service, where it is, and its ETag. */
  async *#documents() {
    let cursor = null;
    // Each pass reads one page of up to 256 documents, of which a test has few.
    for (let page = 0; page < 100; page += 1) {
      const found = await this.provider.scan(cursor, 256);
      for (const { namespace, key } of found.found) {
        const stored = await this.provider.get(namespace, key);
        if (stored) yield { namespace, key, ...stored };
      }
      cursor = found.cursor;
      if (cursor === null) return;
    }
  }

  close() {
    this.down = true;
    this.proxy.close();
    this.server.close();
  }

  /**
   * @param {import('node:http').IncomingMessage} request
   * @param {import('node:http').ServerResponse} response
   */
  async #pass(request, response) {
    const body = await text(request);
    const { method = '', url = '', rawHeaders, headers } = request;
    const path = decoded(url);
    const said = [method, url, path, ...rawHeaders, body].join('\n');
    const authorization = headers.authorization ?? '';
    const sent = { method, url, path, authorization, text: said, status: 503 };
    this.requests.push(sent);
    await this.before?.(sent);
    if (this.#down) {
      response.writeHead(503).end();
      return;
    }
    const options = { method, headers };
    const outgoing = forward(`${this.direct}${url}`, options, (answer) => {
      sent.status = answer.statusCode ?? 0;
      response.writeHead(sent.status, answer.headers);
      answer.pipe(response);
    });
    const end = () => {
      outgoing.destroy();
      response.destroy();
    };
    this.#open.add(end);
    response.once('close', () => {
      this.#open.delete(end);
      outgoing.destroy();
    });
    outgoing.once('error', end);
    outgoing.end(body);
  }
}

/**
 * Serves the documents of `provider` to the desks of the sign-in provider `issuer`, behind a proxy
 * at `url`. The issuer's keys are at `keys`, if not where its discovery document says.
 * @param {import('@qordia/storage-provider-kit').StorageProvider} provider
 * @param {string} issuer
 * @param {string} [keys]
 */
export async function serveState(provider, issuer, keys) {
  const options = {
    provider,
    issuer,
    audience: AUDIENCE,
    log: () => undefined,
    ...(keys === undefined ? {} : { keys }),
  };
  const server = createStorageServer(options);
  const service = new StateService(
    provider,
    server,
    `http://127.0.0.1:${String(await listen(server))}`,
  );
  return Object.assign(service, { url: `http://127.0.0.1:${String(await listen(service.proxy))}` });
}
