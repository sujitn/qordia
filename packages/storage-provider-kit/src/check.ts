import { deepEqual, equal, notEqual, ok } from 'node:assert/strict';
import { randomUUID } from 'node:crypto';

import { Limit } from '@qordia/protocol/storage';

import type { StorageProvider } from './index';
import { longestNamespace } from './namespace';

interface Context {
  readonly provider: StorageProvider;
  /** Makes a namespace of its own for each name, at least `length` long, to empty afterwards. */
  readonly namespace: (name: string, length?: number) => string;
  /** Opens the provider again, onto the same database. */
  readonly open: () => Promise<StorageProvider>;
}

/** An HTTP ETag's characters, without the quotes. */
const ETAG = /^[!#-~]+$/;
/** In the byte order of their UTF-8, which is not that of their UTF-16. */
const ORDERED = ['!', 'A', 'B', 'a', 'b', 'é', '\uffff', '😀'];
const WRITERS = 8;
/** How many pages a scan may take, of the whole database. */
const PAGES = 10_000;

const document = (value: unknown) => JSON.stringify({ revision: { at: 1, by: 'check' }, value });

/** A document of `bytes` bytes of UTF-8, mostly of two bytes each. */
function sized(bytes: number): string {
  const fill = bytes - Buffer.byteLength(document(''));
  const text = document('é'.repeat(Math.floor(fill / 2)) + 'a'.repeat(fill % 2));
  equal(Buffer.byteLength(text), bytes);
  return text;
}

/** Writes `text` over the version `ifMatch`, or where there is nothing, and returns its ETag. */
async function written(
  provider: StorageProvider,
  [at, key]: readonly [string, string],
  text: string,
  ifMatch: string | null = null,
): Promise<string> {
  const put = await provider.put(at, key, text, ifMatch);
  ok(put !== 'conflict', `cannot write ${key}`);
  return put.etag;
}

/** Writes a document at `k` and then replaces it, and returns both ETags. */
async function twice(provider: StorageProvider, at: string): Promise<[string, string]> {
  const first = await written(provider, [at, 'k'], document(1));
  return [first, await written(provider, [at, 'k'], document(2), first)];
}

async function read(provider: StorageProvider, at: string, key: string) {
  const stored = await provider.get(at, key);
  return stored && [stored.document, stored.etag];
}

async function keys(provider: StorageProvider, at: string, after: string | null, limit: number) {
  const entries = await provider.list(at, after, limit);
  return entries.map(({ key }) => key);
}

const CHECKS: Record<string, (context: Context) => Promise<void>> = {
  'has ETags that HTTP can carry': async ({ provider, namespace }) => {
    const at = namespace('a');
    const [first, second] = await twice(provider, at);
    const listed = await provider.list(at, null, 1);
    for (const etag of [first, second, ...listed.map((it) => it.etag)]) {
      ok(ETAG.test(etag), `the ETag ${JSON.stringify(etag)} is not visible ASCII without quotes`);
    }
  },

  'keeps its id and documents when it opens again': async ({ provider, namespace, open }) => {
    const id = await provider.id();
    ok(id.length > 0, 'the id is empty');
    const at = namespace('a');
    const etag = await written(provider, [at, 'k'], document(1));
    const again = await open();
    try {
      equal(await again.id(), id, 'the id changed');
      deepEqual(await read(again, at, 'k'), [document(1), etag], 'the document is gone');
    } finally {
      await again.close();
    }
  },

  'creates only where there is nothing': async ({ provider, namespace }) => {
    const at = namespace('a');
    equal(await provider.get(at, 'k'), null);
    const etag = await written(provider, [at, 'k'], document(1));
    equal(await provider.put(at, 'k', document(2), null), 'conflict');
    equal(await provider.put(at, 'missing', document(2), etag), 'conflict');
    deepEqual(await read(provider, at, 'k'), [document(1), etag]);
  },

  'replaces only the version it was given': async ({ provider, namespace }) => {
    const at = namespace('a');
    const [first, second] = await twice(provider, at);
    notEqual(second, first, 'two versions have one ETag');
    equal(await provider.put(at, 'k', document(3), first), 'conflict');
    deepEqual(await read(provider, at, 'k'), [document(2), second]);
  },

  'removes only the version it was given': async ({ provider, namespace }) => {
    const at = namespace('a');
    const [first, second] = await twice(provider, at);
    equal(await provider.delete(at, 'k', first), 'conflict');
    equal(await provider.delete(at, 'k', second), 'deleted');
    equal(await provider.get(at, 'k'), null);
    equal(await provider.delete(at, 'k', second), 'conflict');
    const third = await written(provider, [at, 'k'], document(3));
    ok(![first, second].includes(third), 'a new document has the ETag of an old one');
  },

  'keeps documents as they came': async ({ provider, namespace }) => {
    const at = namespace('a');
    const odd =
      '{ "revision" : {"at":1.0,"by":"d"},\n"value":[12345678901234567890,"\\u00e9","é😀"] }';
    for (const [key, text] of [
      ['odd', odd],
      ['largest', sized(Limit.bodyBytes)],
    ] as const) {
      await written(provider, [at, key], text);
      ok((await provider.get(at, key))?.document === text, `${key} came back changed`);
    }
  },

  'keeps the longest namespaces and keys': async ({ provider, namespace }) => {
    const at = namespace('long', longestNamespace);
    const longest = ['a', 'é', '😀'].map((it) => it.repeat(Limit.keyBytes / Buffer.byteLength(it)));
    for (const key of [...longest, 'a/b', '../a', '%2F', 'a?b#c']) {
      const etag = await written(provider, [at, key], document(key));
      deepEqual(await read(provider, at, key), [document(key), etag]);
    }
  },

  'keeps namespaces apart': async ({ provider, namespace }) => {
    const [a, ab, upper] = [namespace('a'), namespace('a/b'), namespace('A')];
    await written(provider, [a, 'b/k'], document('a'));
    await written(provider, [ab, 'k'], document('ab'));
    await written(provider, [upper, 'b/k'], document('A'));
    equal((await provider.get(a, 'b/k'))?.document, document('a'));
    equal((await provider.get(ab, 'k'))?.document, document('ab'));
    deepEqual(await keys(provider, a, null, 10), ['b/k']);
    deepEqual(await keys(provider, ab, null, 10), ['k']);
  },

  'lists in the byte order of UTF-8, a page at a time': async ({ provider, namespace }) => {
    const at = namespace('a');
    const etags = new Map<string, string>();
    for (const key of [...ORDERED].reverse()) {
      etags.set(key, await written(provider, [at, key], document(key)));
    }
    const entries = await provider.list(at, null, Limit.documentsPerPage);
    deepEqual(
      entries.map(({ key }) => key),
      ORDERED,
    );
    ok(
      entries.every(({ key, etag }) => etags.get(key) === etag),
      'a list has another ETag',
    );
    deepEqual(await keys(provider, at, 'B', 3), ['a', 'b', 'é']);
    deepEqual(await keys(provider, at, 'b0', 2), ['é', '\uffff']);
    deepEqual(await keys(provider, at, '😀', 5), []);
    deepEqual(await keys(provider, namespace('empty'), null, 5), []);
  },

  'lets one of many writers win': async ({ provider, namespace }) => {
    const at = namespace('a');
    const race = async (ifMatch: string | null, from: number) => {
      const writes = [...Array(WRITERS).keys()].map((i) => document(from + i));
      const puts = await Promise.all(writes.map((text) => provider.put(at, 'k', text, ifMatch)));
      const won = puts.flatMap((put, i) => (put === 'conflict' ? [] : [[writes[i], put.etag]]));
      equal(won.length, 1, `${String(won.length)} of ${String(WRITERS)} writers won`);
      deepEqual(await read(provider, at, 'k'), won[0]);
      return won[0]?.[1] ?? null;
    };
    await race(await race(null, 0), WRITERS);
  },

  'scans every document, a page at a time': async ({ provider, namespace }) => {
    const mine = [namespace('a'), namespace('b')].flatMap(
      (at) =>
        [
          [at, '1'],
          [at, '2'],
        ] as const,
    );
    for (const location of mine) {
      await written(provider, location, document(location[1]));
    }
    const seen = new Set<string>();
    let cursor: string | null = null;
    // Small pages first, to see one follow another, then large ones through what else is there.
    for (let page = 0; page < PAGES && (page === 0 || cursor !== null); page += 1) {
      const limit = page < 2 ? 2 : Limit.documentsPerPage;
      const scanned = await provider.scan(cursor, limit);
      ok(scanned.found.length <= limit, 'a page is too long');
      for (const { namespace: at, key } of scanned.found) {
        ok(!seen.has(`${at}\n${key}`), 'a document is in two pages');
        seen.add(`${at}\n${key}`);
      }
      notEqual(scanned.cursor, cursor, 'the cursor does not move');
      cursor = scanned.cursor;
    }
    equal(cursor, null, 'the scan does not end');
    ok(
      mine.every(([at, key]) => seen.has(`${at}\n${key}`)),
      'the scan misses documents',
    );
  },
};

/** Removes what a check left. */
async function empty(provider: StorageProvider, namespaces: readonly string[]): Promise<void> {
  for (const at of namespaces) {
    const entries = await provider.list(at, null, Limit.documentsPerPage);
    await Promise.all(entries.map(({ key, etag }) => provider.delete(at, key, etag)));
  }
}

/**
 * Checks that the provider that `open` makes keeps documents as `@qordia/storage-server` needs, in
 * namespaces of its own, and removes what it wrote. `open` makes the provider as the server does
 * when it starts, onto the same database each time. It throws at the first check that fails, with
 * that check's name.
 */
export async function checkProvider(open: () => Promise<StorageProvider>): Promise<void> {
  const run = randomUUID();
  const provider = await open();
  try {
    for (const [name, check] of Object.entries(CHECKS)) {
      const namespaces: string[] = [];
      const namespace = (it: string, length = 0) => {
        const made = `qordia-check/${run}/${name}/${it}`.padEnd(length, '.');
        namespaces.push(made);
        return made;
      };
      try {
        await check({ provider, namespace, open });
      } catch (error) {
        const why = error instanceof Error ? error.message : String(error);
        throw new Error(`${name}: ${why}`, { cause: error });
      } finally {
        // A provider that fails a check may fail this too, which would hide why.
        await empty(provider, namespaces).catch(() => undefined);
      }
    }
  } finally {
    await provider.close();
  }
}
