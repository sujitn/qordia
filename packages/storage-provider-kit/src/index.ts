/**
 * What a storage provider implements, so that `@qordia/storage-server` keeps the Storage
 * Protocol's documents in a database, and the checks that every provider must pass. The server
 * does the rest: tokens, limits and the shape of documents.
 *
 * @packageDocumentation
 */
export { checkProvider } from './check';
export { MemoryProvider } from './memory';
export { longestNamespace, namespace, userKey } from './namespace';
export { type Placed, scanFrom, scanPage } from './scan';

/** A document as a provider keeps it. */
export interface Stored {
  /** Its JSON text, as it came. */
  readonly document: string;
  /** Names this version. Two versions share one only if their text is the same. */
  readonly etag: string;
}

/** A document in a list: its key and ETag. */
export interface Entry {
  readonly key: string;
  readonly etag: string;
}

/** Where a document is. */
export interface Location {
  readonly namespace: string;
  readonly key: string;
}

/**
 * Keeps JSON documents by namespace and key. The server makes each namespace with `namespace`, so
 * a provider only keeps namespaces apart, and needs to know nothing else of them.
 *
 * An ETag is visible ASCII without quotes, which the server adds. A `limit` is at least 1.
 */
export interface StorageProvider {
  /** Names the documents. It stays the same while they last, and a new database has a new one. */
  id(): Promise<string>;
  /** The document at `key`, if there is one. */
  get(namespace: string, key: string): Promise<Stored | null>;
  /**
   * Keeps `document` at `key` if there is none there and `ifMatch` is `null`, or if the one there
   * has the ETag `ifMatch`, as one atomic step.
   */
  put(
    namespace: string,
    key: string,
    document: string,
    ifMatch: string | null,
  ): Promise<{ readonly etag: string } | 'conflict'>;
  /** Removes the document at `key` if it has the ETag `ifMatch`, as one atomic step. */
  delete(namespace: string, key: string, ifMatch: string): Promise<'deleted' | 'conflict'>;
  /** The first `limit` documents with keys after `after`, in the byte order of their UTF-8. */
  list(namespace: string, after: string | null, limit: number): Promise<readonly Entry[]>;
  /**
   * At most `limit` documents of any namespace, after `cursor`, in an order of the provider's, and
   * the cursor for the rest: `null` once there is none. For `qordia storage export`.
   */
  scan(
    cursor: string | null,
    limit: number,
  ): Promise<{ readonly found: readonly Location[]; readonly cursor: string | null }>;
  /** Lets go of the database. */
  close(): Promise<void>;
}

/**
 * What a provider package exports as its default: it makes the provider from the server's
 * settings, such as `QORDIA_POSTGRES_URL`, when the server starts.
 */
export type CreateProvider = (
  env: Readonly<Record<string, string | undefined>>,
) => Promise<StorageProvider>;
