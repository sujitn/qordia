import { randomUUID } from 'node:crypto';

import type { StorageProvider, Stored } from './index';

/** Orders text as the bytes of its UTF-8 do. */
function byUtf8(a: string, b: string): number {
  return Buffer.compare(Buffer.from(a), Buffer.from(b));
}

/**
 * A provider that keeps documents in memory until the server stops: for tests, and as an example
 * of a provider. Each one has an id of its own, as its documents go with it.
 */
export class MemoryProvider implements StorageProvider {
  readonly #id = randomUUID();
  readonly #namespaces = new Map<string, Map<string, Stored>>();
  #versions = 0;

  id(): Promise<string> {
    return Promise.resolve(this.#id);
  }

  get(namespace: string, key: string) {
    return Promise.resolve(this.#namespaces.get(namespace)?.get(key) ?? null);
  }

  put(
    namespace: string,
    key: string,
    document: string,
    ifMatch: string | null,
  ): ReturnType<StorageProvider['put']> {
    const documents = this.#namespaces.get(namespace) ?? new Map<string, Stored>();
    if ((documents.get(key)?.etag ?? null) !== ifMatch) {
      return Promise.resolve('conflict');
    }
    this.#versions += 1;
    const etag = String(this.#versions);
    this.#namespaces.set(namespace, documents.set(key, { document, etag }));
    return Promise.resolve({ etag });
  }

  delete(namespace: string, key: string, ifMatch: string): ReturnType<StorageProvider['delete']> {
    const documents = this.#namespaces.get(namespace);
    if (documents?.get(key)?.etag !== ifMatch) {
      return Promise.resolve('conflict');
    }
    documents.delete(key);
    if (documents.size === 0) {
      this.#namespaces.delete(namespace);
    }
    return Promise.resolve('deleted');
  }

  list(namespace: string, after: string | null, limit: number) {
    const documents = [...(this.#namespaces.get(namespace) ?? [])];
    const later = documents.filter(([key]) => after === null || byUtf8(key, after) > 0);
    const entries = later.map(([key, { etag }]) => ({ key, etag }));
    return Promise.resolve(entries.sort((a, b) => byUtf8(a.key, b.key)).slice(0, limit));
  }

  /** Its cursor is the last location of the page, as JSON. */
  scan(cursor: string | null, limit: number) {
    const all = [...this.#namespaces].flatMap(([namespace, documents]) =>
      [...documents.keys()].map((key) => ({
        namespace,
        key,
        at: JSON.stringify([namespace, key]),
      })),
    );
    const later = all.filter(({ at }) => cursor === null || byUtf8(at, cursor) > 0);
    const page = later.sort((a, b) => byUtf8(a.at, b.at)).slice(0, limit);
    const last = later.length > limit ? page.at(-1)?.at : undefined;
    const found = page.map(({ namespace, key }) => ({ namespace, key }));
    return Promise.resolve({ found, cursor: last ?? null });
  }

  close() {
    return Promise.resolve();
  }
}
