import {
  type IncomingMessage,
  type Server,
  type ServerResponse,
  createServer as createHttpServer,
} from 'node:http';
import { createServer as createHttpsServer } from 'node:https';

import { documentKinds, documentScopes } from '@qordia/protocol/storage';
import type { StorageProvider } from '@qordia/storage-provider-kit';

import { access } from './access';
import { Streams } from './events';
import { refuse } from './refusal';
import { type Service, route } from './routes';

/** What a storage service is made of. */
export interface StorageServerOptions {
  /** Where it keeps documents. */
  readonly provider: StorageProvider;
  /** The one sign-in provider whose tokens it trusts, as `iss` names it. */
  readonly issuer: string;
  /** What tokens must have in `aud`. */
  readonly audience: string;
  /** Where the issuer's keys are, if not where its discovery document says. */
  readonly keys?: string;
  /** A certificate and its key, in PEM, to serve HTTPS rather than HTTP. */
  readonly tls?: { readonly cert: string; readonly key: string };
  /** Hears a line for each request, without tokens, keys or documents. */
  readonly log?: (line: string) => void;
}

/** What a log may say of a path. */
const NAMED = new Set<string>([
  'v1',
  'capabilities',
  'events',
  ...documentScopes,
  ...documentKinds,
]);

/** A server that answers the Storage Protocol v1 with the documents of `options.provider`. */
export function createStorageServer(options: StorageServerOptions): Server {
  const check = access(options.issuer, options.audience, options.keys);
  const log =
    options.log ??
    ((line: string) => {
      console.log(line);
    });
  const service: Service = { provider: options.provider, streams: new Streams() };
  const answer = async (request: IncomingMessage, response: ServerResponse) => {
    const started = Date.now();
    const url = new URL(request.url ?? '/', 'http://storage');
    response.once('close', () => {
      const path = url.pathname.split('/').map((part) => (NAMED.has(part) ? part : part && '*'));
      const took = `${String(Date.now() - started)}ms`;
      log(`${request.method ?? ''} ${path.join('/')} ${String(response.statusCode)} ${took}`);
    });
    try {
      await route(service, await check(request.headers.authorization), url, request, response);
    } catch (error) {
      refuse(response, error, log);
    }
  };
  const listener = (request: IncomingMessage, response: ServerResponse) => {
    void answer(request, response);
  };
  return options.tls ? createHttpsServer(options.tls, listener) : createHttpServer(listener);
}
