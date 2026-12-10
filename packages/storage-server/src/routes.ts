import type { IncomingMessage, ServerResponse } from 'node:http';

import { Limit } from '@qordia/protocol/storage';
import type { StorageProvider } from '@qordia/storage-provider-kit';

import type { Who } from './access';
import type { Streams } from './events';
import { Refusal, json, notFound } from './refusal';
import { deskOf, documentOf, expected, ifMatch, keyOf, placeOf } from './rules';

/** How long a provider may take to answer, in ms. */
const PATIENCE = 30_000;

/** What requests are answered with. */
export interface Service {
  readonly provider: StorageProvider;
  readonly streams: Streams;
}

/** A request to a place, by a user. */
interface Asked {
  readonly service: Service;
  readonly who: Who;
  readonly desk: string;
  readonly place: ReturnType<typeof placeOf>;
  readonly request: IncomingMessage;
  readonly response: ServerResponse;
}

const quoted = (etag: string) => `"${etag}"`;
const stale = () => new Refusal(412, 'conflict', 'the document has changed since it was read');
const readOnly = () => new Refusal(403, 'permission_denied', "the team's documents are read-only");

/** What `work` gives, or 503 if the provider takes too long. */
async function within<T>(work: Promise<T>): Promise<T> {
  let timer: NodeJS.Timeout | undefined;
  const late = new Promise<never>((_, reject) => {
    timer = setTimeout(() => {
      reject(new Refusal(503, 'timeout', 'the database takes too long'));
    }, PATIENCE);
  });
  try {
    return await Promise.race([work, late]);
  } finally {
    clearTimeout(timer);
  }
}

function only(request: IncomingMessage, method: string): void {
  if (request.method !== method) throw new Refusal(405, 'invalid_input', 'no such method here');
}

/** Answers the request of `who` for the path `parts`, below `/`. */
export async function route(
  service: Service,
  who: Who,
  url: URL,
  request: IncomingMessage,
  response: ServerResponse,
): Promise<void> {
  const parts = url.pathname.split('/').slice(1);
  const [v1, desk, scope, kind, key] = parts;
  if (v1 === 'v1' && parts.length === 2 && desk === 'capabilities') {
    only(request, 'GET');
    json(response, 200, { id: await within(service.provider.id()), live: true });
    return;
  }
  if (v1 !== 'v1' || parts.length < 3 || parts.length > 5)
    throw notFound('there is no such endpoint');
  if (parts.length === 3 && scope === 'events') {
    only(request, 'GET');
    service.streams.open(who, deskOf(desk), response);
    return;
  }
  const named = deskOf(desk);
  const asked = {
    service,
    who,
    desk: named,
    place: placeOf(who, named, scope, kind),
    request,
    response,
  };
  if (parts.length === 4) {
    only(request, 'GET');
    await list(asked, url.searchParams.get('after'));
    return;
  }
  await document(asked, keyOf('the key', key));
}

async function list({ service, place, response }: Asked, after: string | null) {
  const from = after === null ? null : keyOf('`after`', after);
  const rows = Limit.documentsPerPage + 1;
  const entries = await within(service.provider.list(place.namespace, from, rows));
  const page = entries.slice(0, Limit.documentsPerPage);
  const next = entries.length > page.length ? { next: page.at(-1)?.key } : {};
  const documents = page.map(({ key, etag }) => ({ key, etag: quoted(etag) }));
  json(response, 200, { documents, ...next });
}

async function document(asked: Asked, key: string) {
  const { service, who, desk, place, request, response } = asked;
  const { provider, streams } = service;
  if (request.method === 'GET') {
    const stored = await within(provider.get(place.namespace, key));
    if (stored === null) throw notFound();
    response.writeHead(200, { 'content-type': 'application/json', etag: quoted(stored.etag) });
    response.end(stored.document);
    return;
  }
  if (request.method !== 'PUT' && request.method !== 'DELETE') {
    throw new Refusal(405, 'invalid_input', 'no such method here');
  }
  if (place.scope === 'team') throw readOnly();
  const headers: Record<string, string> = {};
  if (request.method === 'PUT') {
    headers['etag'] = quoted(await write(asked, key));
  } else {
    await remove(asked, key);
  }
  response.writeHead(204, headers).end();
  streams.changed(who.user, desk, { scope: place.scope, kind: place.kind });
}

/** Writes the document of the request, and returns its ETag. */
async function write({ service, place, request }: Asked, key: string): Promise<string> {
  const known = expected(request);
  const text = await documentOf(request);
  if (known === null) {
    const all = await within(service.provider.list(place.namespace, null, Limit.documentsPerPlace));
    if (all.length >= Limit.documentsPerPlace) {
      throw new Refusal(413, 'limit_exceeded', 'the place has as many documents as it may');
    }
  }
  const put = await within(service.provider.put(place.namespace, key, text, known));
  if (put === 'conflict') throw stale();
  return put.etag;
}

async function remove({ service, place, request }: Asked, key: string): Promise<void> {
  const deleted = await within(service.provider.delete(place.namespace, key, ifMatch(request)));
  if (deleted === 'conflict') throw stale();
}
