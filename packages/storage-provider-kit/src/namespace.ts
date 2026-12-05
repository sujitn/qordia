import { createHash } from 'node:crypto';

import type { DocumentKind } from '@qordia/protocol';
import { Limit } from '@qordia/protocol/storage';

/** The user `subject` of the sign-in provider `issuer`, as the Rust stores know them. */
export function userKey(issuer: string, subject: string): string {
  const length = Buffer.alloc(8);
  // With its length, so no two pairs hash the same text.
  length.writeBigUInt64LE(BigInt(Buffer.byteLength(issuer)));
  return createHash('sha256').update(length).update(issuer).update(subject).digest('hex');
}

/**
 * Where a desk's documents of one kind are: those of the user with the key `user`, or the team's.
 * It is the same text as a place of the Rust stores, so both servers can share one database.
 */
export function namespace(desk: string, user: string | null, kind: DocumentKind): string {
  return `${desk}/${user === null ? 'team' : `user.${user}`}/${kind}`;
}

/** Every kind, which TypeScript keeps in step with the schema. */
const KINDS: Record<DocumentKind, null> = {
  workspace: null,
  state: null,
  settings: null,
  theme: null,
};

/** How long the longest namespace is, for providers that size their columns. */
export const longestNamespace = Math.max(
  ...(Object.keys(KINDS) as DocumentKind[]).map(
    (kind) => namespace('d'.repeat(Limit.deskLength), userKey('', ''), kind).length,
  ),
);
