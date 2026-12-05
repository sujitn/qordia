// A state service in memory that records what desks send it, byte for byte. It does what
// schemas/state-api.yaml asks, except that it trusts every token.
import { createServer } from 'node:http';
import { text } from 'node:stream/consumers';

import { listen } from '../runtime/launch.mjs';

const UTF8 = new TextDecoder('utf-8', { fatal: true });

/**
 * The text in a segment, or `undefined` unless the segment is its one spelling in base64url.
 * @param {string} segment
 */
function decoded(segment) {
  const bytes = Buffer.from(segment, 'base64url');
  try {
    return bytes.toString('base64url') === segment ? UTF8.decode(bytes) : undefined;
  } catch {
    return undefined;
  }
}

/**
 * The place and document that a path names, with the desk and key that are in base64url there,
 * or `undefined` if it names none.
 * @param {string} pathname
 */
function named(pathname) {
  const [desk = '', scope, kind, key] = pathname.split('/').slice(2);
  const parts = [decoded(desk), scope, kind];
  const text = key === undefined ? '' : decoded(key);
  if (parts.includes(undefined) || text === undefined) {
    return undefined;
  }
  const place = parts.join('/');
  return { place, at: key === undefined ? undefined : `${place}/${text}` };
}

/**
 * Starts a service. While `down`, it refuses every request. Its record of each request has the
 * path with what is in base64url decoded.
 */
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
   * @param {string} pathname
   * @param {ReturnType<typeof named>} name
   * @param {string} body
   * @returns {{ status: number, etag?: string, body?: string }}
   */
  function answer(request, pathname, name, body) {
    if (service.down) {
      return { status: 503 };
    }
    if (pathname === '/v1/capabilities') {
      return { status: 200, body: JSON.stringify({ id: 'test', live: false }) };
    }
    if (name === undefined) {
      // It has no stream of changes, and every other path names a place.
      return { status: pathname.endsWith('/events') ? 404 : 400 };
    }
    if (name.at === undefined) {
      return { status: 200, body: JSON.stringify(list(`${name.place}/`)) };
    }
    if (request.method !== 'GET') {
      return change(name.at, request, body);
    }
    const there = documents.get(name.at);
    return there ? { status: 200, ...there } : { status: 404 };
  }

  const server = createServer((request, response) => {
    text(request)
      .then((body) => {
        const { pathname } = new URL(request.url ?? '', service.url);
        const name = named(pathname);
        const path = name?.at ?? name?.place ?? pathname;
        const { method, url, rawHeaders } = request;
        requests.push([method, url, path, ...rawHeaders, body].join('\n'));
        const { status, etag, body: found } = answer(request, pathname, name, body);
        response.writeHead(status, etag ? { etag } : {}).end(found);
      })
      .catch(console.error);
  });
  service.url = `http://127.0.0.1:${String(await listen(server))}`;
  return service;
}
