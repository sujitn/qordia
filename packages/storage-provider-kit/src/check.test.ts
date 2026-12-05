import { setImmediate } from 'node:timers/promises';

import { describe, expect, it } from 'vitest';

import { MemoryProvider, checkProvider, longestNamespace } from './index';

class Careless extends MemoryProvider {
  override put(namespace: string, key: string, document: string) {
    const found = super.get(namespace, key);
    return found.then((it) => super.put(namespace, key, document, it?.etag ?? null));
  }
}

class Quoted extends MemoryProvider {
  override put(namespace: string, key: string, document: string, ifMatch: string | null) {
    const put = super.put(namespace, key, document, ifMatch);
    return put.then((it) => (it === 'conflict' ? it : { etag: `"${it.etag}"` }));
  }
}

/** Checks the ETag, then writes a moment later whatever is there by then. */
class Racy extends MemoryProvider {
  override put(namespace: string, key: string, document: string, ifMatch: string | null) {
    return super.get(namespace, key).then(async (found) => {
      if ((found?.etag ?? null) !== ifMatch) {
        return 'conflict' as const;
      }
      await setImmediate();
      const now = await super.get(namespace, key);
      return super.put(namespace, key, document, now?.etag ?? null);
    });
  }
}

class Reformatting extends MemoryProvider {
  override get(namespace: string, key: string) {
    return super.get(namespace, key).then((it) => {
      const parsed: unknown = it && JSON.parse(it.document);
      return it && { ...it, document: JSON.stringify(parsed) };
    });
  }
}

class Short extends MemoryProvider {
  override put(namespace: string, key: string, document: string, ifMatch: string | null) {
    if (namespace.length >= longestNamespace) {
      return Promise.reject(new Error('the namespace is too long'));
    }
    return super.put(namespace, key, document, ifMatch);
  }
}

class Shared extends MemoryProvider {
  override get(_: string, key: string) {
    return super.get('', key);
  }
  override put(_: string, key: string, document: string, ifMatch: string | null) {
    return super.put('', key, document, ifMatch);
  }
  override delete(_: string, key: string, ifMatch: string) {
    return super.delete('', key, ifMatch);
  }
  override list(_: string, after: string | null, limit: number) {
    return super.list('', after, limit);
  }
}

/** Keeps each document under its namespace and key joined by a slash, as a bucket might. */
class Joined extends MemoryProvider {
  override get(namespace: string, key: string) {
    return super.get('', `${namespace}/${key}`);
  }
  override put(namespace: string, key: string, document: string, ifMatch: string | null) {
    return super.put('', `${namespace}/${key}`, document, ifMatch);
  }
  override delete(namespace: string, key: string, ifMatch: string) {
    return super.delete('', `${namespace}/${key}`, ifMatch);
  }
}

class Utf16 extends MemoryProvider {
  override list(namespace: string, after: string | null, limit: number) {
    return super.list(namespace, null, 1_024).then((entries) => {
      const later = entries.filter(({ key }) => after === null || key > after);
      return later.sort((a, b) => (a.key < b.key ? -1 : 1)).slice(0, limit);
    });
  }
}

class Endless extends MemoryProvider {
  override scan(_: string | null, limit: number) {
    return super.scan(null, limit).then(({ found }) => ({ found, cursor: 'again' }));
  }
}

const once = (provider: MemoryProvider) => () => Promise.resolve(provider);

describe('checkProvider', () => {
  it('passes the provider in memory, and leaves nothing behind', async () => {
    const provider = new MemoryProvider();
    await checkProvider(once(provider));
    expect((await provider.scan(null, 10)).found).toEqual([]);
  });

  it.each([
    ['keeps its id and documents when it opens again', 'forgets', () => new MemoryProvider()],
    ['creates only where there is nothing', 'writes over anything', once(new Careless())],
    ['has ETags that HTTP can carry', 'quotes ETags', once(new Quoted())],
    ['keeps documents as they came', 'reformats JSON', once(new Reformatting())],
    ['keeps the longest namespaces and keys', 'has a short column', once(new Short())],
    ['keeps namespaces apart', 'has one namespace', once(new Shared())],
    ['keeps namespaces apart', 'joins namespaces and keys', once(new Joined())],
    ['lists in the byte order of UTF-8, a page at a time', 'sorts UTF-16', once(new Utf16())],
    ['lets one of many writers win', 'races', once(new Racy())],
    ['scans every document, a page at a time', 'scans forever', once(new Endless())],
  ])('fails "%s" for a provider that %s', async (name, _, open) => {
    await expect(checkProvider(() => Promise.resolve(open()))).rejects.toThrow(`${name}: `);
  });
});
