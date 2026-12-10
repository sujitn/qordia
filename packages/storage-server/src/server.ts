import {
  type IncomingMessage,
  type Server,
  type ServerResponse,
  createServer as createHttpServer,
} from 'node:http';
import { createServer as createHttpsServer } from 'node:https';

import type { AuditRecord, ErrorCode } from '@qordia/protocol';
import { documentKinds, documentScopes } from '@qordia/protocol/storage';
import type { StorageProvider } from '@qordia/storage-provider-kit';

import { type Who, access } from './access';
import { recordOf, toStdout } from './audit';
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
  /** Hears a line for each request, without tokens, keys or documents. By default, on stderr. */
  readonly log?: (line: string) => void;
  /**
   * Hears the audit record of each document written or deleted, and of each write or delete
   * refused, by place and never by document. By default, a line of JSON each on stdout.
   */
  readonly audit?: (record: AuditRecord) => void | Promise<void>;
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
  const { issuer } = options;
  const check = access(issuer, options.audience, options.keys);
  const log =
    options.log ??
    ((line: string) => {
      console.error(line);
    });
  const audit = options.audit ?? toStdout;
  const service: Service = { provider: options.provider, streams: new Streams() };
  const answer = async (request: IncomingMessage, response: ServerResponse) => {
    const started = Date.now();
    const url = new URL(request.url ?? '/', 'http://storage');
    response.once('close', () => {
      const path = url.pathname.split('/').map((part) => (NAMED.has(part) ? part : part && '*'));
      const took = `${String(Date.now() - started)}ms`;
      log(`${request.method ?? ''} ${path.join('/')} ${String(response.statusCode)} ${took}`);
    });
    let who: Who | undefined;
    let code: ErrorCode | undefined;
    try {
      who = await check(request.headers.authorization);
      await route(service, who, url, request, response);
    } catch (error) {
      code = refuse(response, error, log).code;
    }
    try {
      const record = recordOf(issuer, request.method, url, who, code);
      if (record !== undefined) await audit(record);
    } catch (error) {
      log(`cannot record a request: ${String(error)}`);
    }
  };
  const listener = (request: IncomingMessage, response: ServerResponse) => {
    void answer(request, response);
  };
  return options.tls ? createHttpsServer(options.tls, listener) : createHttpServer(listener);
}
