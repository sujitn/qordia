// The audit records of the documents the service writes and deletes, and of the writes and
// deletes it refuses: by place, never by document, unsealed, as one line of JSON each.
import { readFileSync } from 'node:fs';
import { hostname, release, type } from 'node:os';

import type { AuditRecord, ErrorCode } from '@qordia/protocol';
import { isDocumentKind, isDocumentScope } from '@qordia/protocol/storage';

import type { Who } from './access';
import { deskOf, keyOf } from './rules';

/** The program and the computer that every record names. */
const ORIGIN = {
  service: {
    name: '@qordia/storage-server',
    version: (
      JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8')) as {
        version: string;
      }
    ).version,
  },
  machine: { name: hostname(), os: `${type()} ${release()}` },
} as const;

/** Writes `record` on stdout as one line of JSON. */
export function toStdout(record: AuditRecord): void {
  process.stdout.write(`${JSON.stringify(record)}\n`);
}

/**
 * The record of the request `method` to `url`, if it is a write or a delete: done for `who`, or
 * refused with `code`. Only a request whose token is verified names its desk and place, and only
 * as the protocol spells them, so that whoever sends one cannot choose what its record says.
 */
export function recordOf(
  issuer: string,
  method: string | undefined,
  url: URL,
  who: Who | undefined,
  code: ErrorCode | undefined,
): AuditRecord | undefined {
  const parts = url.pathname.split('/').slice(1);
  if (parts[0] !== 'v1' || parts.length !== 5 || (method !== 'PUT' && method !== 'DELETE')) {
    return undefined;
  }
  const done = method === 'PUT' ? 'storage.written' : 'storage.deleted';
  return {
    time: new Date().toISOString(),
    ...(code === undefined
      ? { type: done, outcome: 'success' }
      : { type: 'storage.refused', outcome: 'failure', code }),
    ...ORIGIN,
    ...(who === undefined ? {} : { user: { issuer, id: who.id }, ...named(parts) }),
  };
}

/** The desk and the place that the path `[v1, desk, scope, kind, key]` names, for a record. */
function named([, desk, scope, kind, key]: string[]): Pick<AuditRecord, 'desk' | 'storage'> {
  const id = spelled(() => deskOf(desk));
  const document = spelled(() => keyOf('the key', key));
  if (id === undefined || !isDocumentScope(scope) || !isDocumentKind(kind) || !document) return {};
  return { desk: { id }, storage: { scope, kind, key: document } };
}

/** What `read` gives, or `undefined` if what it reads is not spelled as the protocol spells it. */
function spelled(read: () => string): string | undefined {
  try {
    return read();
  } catch {
    return undefined;
  }
}
