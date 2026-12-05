// A state service in memory that records what desks send it, byte for byte. It does what
// schemas/state-api.yaml asks, except that it trusts every token.
import { createServer } from 'node:http';
import { text } from 'node:stream/consumers';

import { listen } from '../runtime/launch.mjs';

/** Starts a service. While `down`, it refuses every request. */
export async function serveState() {
  /** @type {Map<string, { etag: string, body: string }>} */
  const documents = new Map();
  /** @type {string[]} */
  const requests = [];
  const service = { url: '', down: false, documents, requests, close: () => server.close() };
  let versions = 0;

  /** @param {string} place */
  function list(place) {
    const found = [...documents].filter(([at]) => at.startsWith(place));
    return { documents: found.map(([at, { etag }]) => ({ key: at.slice(place.length), etag })) };
  }

  /**
   * Replaces or deletes a document, if it is the one that the desk knows.
   * @param {string} at
   * @param {import('node:http').IncomingMessage} request
   * @param {string} body
   */
  function change(at, { method, headers }, body) {
    const there = documents.get(at);
    const fits = there ? headers['if-match'] === there.etag : headers['if-none-match'] === '*';
    if (!fits) {
      return { status: 412 };
    }
    if (method === 'DELETE') {
      documents.delete(at);
      return { status: 204 };
    }
    versions += 1;
    const etag = `"${String(versions)}"`;
    documents.set(at, { etag, body });
    return { status: 204, etag };
  }

  /**
   * @param {import('node:http').IncomingMessage} request
   * @param {string} body
   * @returns {{ status: number, etag?: string, body?: string }}
   */
  function answer(request, body) {
    if (service.down) {
      return { status: 503 };
    }
    const { pathname } = new URL(request.url ?? '', service.url);
    const path = pathname.split('/').slice(2).map(decodeURIComponent);
    if (path[0] === 'capabilities') {
      return { status: 200, body: JSON.stringify({ id: 'test', live: false }) };
    }
    const at = path.join('/');
    if (path.length === 3) {
      return { status: 200, body: JSON.stringify(list(`${at}/`)) };
    }
    if (request.method !== 'GET') {
      return change(at, request, body);
    }
    const there = documents.get(at);
    return there ? { status: 200, ...there } : { status: 404 };
  }

  const server = createServer((request, response) => {
    text(request)
      .then((body) => {
        requests.push([request.method, request.url, ...request.rawHeaders, body].join('\n'));
        const { status, etag, body: found } = answer(request, body);
        response.writeHead(status, etag ? { etag } : {}).end(found);
      })
      .catch(console.error);
  });
  service.url = `http://127.0.0.1:${String(await listen(server))}`;
  return service;
}
