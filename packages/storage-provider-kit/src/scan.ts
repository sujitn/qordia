import type { Location, StorageProvider } from './index';

/** A document's namespace, kept as `place`, and its key, as a database row. */
export interface Placed {
  readonly place: string;
  readonly key: string;
}

/**
 * The place and key that a scan from `cursor` goes on after, for a provider that scans in the order
 * of place and key and makes its cursors with `scanPage`.
 */
export function scanFrom(cursor: string | null): readonly [place: string, key: string] {
  return cursor === null ? ['', ''] : (JSON.parse(cursor) as [string, string]);
}

/** What `scan` returns for `rows`, the first `limit` after its cursor, in the order of place and key. */
export function scanPage(
  rows: readonly Placed[],
  limit: number,
): Awaited<ReturnType<StorageProvider['scan']>> {
  const last = rows.length < limit ? undefined : rows.at(-1);
  return {
    found: rows.map(({ place, key }): Location => ({ namespace: place, key })),
    cursor: last === undefined ? null : JSON.stringify([last.place, last.key]),
  };
}
