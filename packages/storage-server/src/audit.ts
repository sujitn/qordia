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

/**
 * Writes `record` on stdout as one line of JSON, through `console`, which goes on when stdout is
 * closed.
 */
export function toStdout(record: AuditRecord): void {
  console.log(JSON.stringify(record));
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
  if (!isDocumentScope(scope) || !isDocumentKind(kind)) return {};
  try {
    return { desk: { id: deskOf(desk) }, storage: { scope, kind, key: keyOf('the key', key) } };
  } catch {
    return {};
  }
}
