import type { AddressInfo } from 'node:net';
import { setTimeout as sleep } from 'node:timers/promises';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import type { AuditRecord } from '@qordia/protocol';
import { toSegment } from '@qordia/protocol/storage';
import { type TestIssuer, checkService, testIssuer } from '@qordia/storage-conformance';
import { MemoryProvider, type StorageProvider } from '@qordia/storage-provider-kit';

import { type StorageServerOptions, createStorageServer } from './index';

const AUDIENCE = 'qordia.state';
/** A document with a marker that no record may hold. */
const DOCUMENT = JSON.stringify({ revision: { at: 1, by: 'a' }, value: { note: 'DOCSECRET' } });
/** A line of the log: no desk, key or token. */
const LINE = /^(GET|PUT|DELETE) [/\w*]* \d{3} \d+ms$/;

let issuer: TestIssuer;
beforeAll(async () => {
  issuer = await testIssuer();
});
afterAll(() => issuer.close());

/** Runs `use` with a server of `options` over `provider`, and returns what it logged and recorded. */
async function serve(
  provider: StorageProvider,
  use: (url: string) => Promise<void>,
  options: Partial<StorageServerOptions> = {},
): Promise<{ lines: string[]; records: AuditRecord[] }> {
  const lines: string[] = [];
  const records: AuditRecord[] = [];
  const server = createStorageServer({
    provider,
    issuer: issuer.issuer,
    audience: AUDIENCE,
    log: (line) => lines.push(line),
    audit: (record) => {
      records.push(record);
    },
    ...options,
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  try {
    await use(`http://127.0.0.1:${String((server.address() as AddressInfo).port)}`);
  } finally {
    server.closeAllConnections();
    server.close();
  }
  return { lines, records };
}

/** The checks of the conformance suite that the service at `url` does not pass. */
async function unpassed(url: string) {
  const results = await checkService({
    url,
    token: await issuer.token('alice', AUDIENCE),
    otherToken: await issuer.token('bob', AUDIENCE),
    badTokens: await issuer.badTokens('alice', AUDIENCE),
  });
  return results.filter(({ outcome }) => outcome !== 'passed');
}

/** Keeps every user's documents in one place. */
class Shared extends MemoryProvider {
  override get(_: string, key: string) {
    return super.get('', key);
  }
  override put(_: string, key: string, text: string, ifMatch: string | null) {
    return super.put('', key, text, ifMatch);
  }
  override list(_: string, after: string | null, limit: number) {
    return super.list('', after, limit);
  }
}

/** Replaces whatever is there. */
class Careless extends MemoryProvider {
  override async put(at: string, key: string, text: string) {
    return super.put(at, key, text, (await super.get(at, key))?.etag ?? null);
  }
}

/** Lists keys in the order of their UTF-16. */
class Utf16 extends MemoryProvider {
  override async list(at: string, after: string | null, limit: number) {
    const all = await super.list(at, null, 2_000);
    const later = all.filter(({ key }) => after === null || key > after);
    return later.sort((a, b) => (a.key < b.key ? -1 : 1)).slice(0, limit);
  }
}

/** Checks, then writes, and lets others in between. */
class Racy extends MemoryProvider {
  override async put(at: string, key: string, text: string, ifMatch: string | null) {
    if (((await super.get(at, key))?.etag ?? null) !== ifMatch) return 'conflict';
    await sleep(20);
    return super.put(at, key, text, (await super.get(at, key))?.etag ?? null);
  }
}

/** Fails to reach its database. */
class Unreachable extends MemoryProvider {
  override id(): Promise<string> {
    return Promise.reject(new Error('the password is wrong'));
  }
}

/** Providers that the suite must find broken, and the check that must fail. */
const CONTROLS: [string, () => StorageProvider][] = [
  ['keeps users apart, whatever the URL says', () => new Shared()],
  ['changes a document only as the one that the desk knows', () => new Careless()],
  ['lists keys in the byte order of UTF-8, a page at a time', () => new Utf16()],
  ['lets one desk win when many change a document at once', () => new Racy()],
];

describe('the storage server', () => {
  it('passes the conformance suite, and logs no desk, key or token', async () => {
    const { lines } = await serve(new MemoryProvider(), async (url) => {
      expect(await unpassed(url)).toEqual([]);
    });
    expect(lines.filter((line) => !LINE.test(line))).toEqual([]);
  }, 120_000);

  it.each(CONTROLS)(
    'makes the suite fail "%s" for a broken provider',
    async (name, broken) => {
      await serve(broken(), async (url) => {
        expect((await unpassed(url)).map((it) => it.name)).toContain(name);
      });
    },
    120_000,
  );

  it('keeps what went wrong in the database from users, and logs it', async () => {
    const { lines } = await serve(new Unreachable(), async (url) => {
      const token = await issuer.token('alice', AUDIENCE);
      const answer = await fetch(`${url}/v1/capabilities`, {
        headers: { authorization: `Bearer ${token}` },
      });
      expect(answer.status).toBe(503);
      expect(await answer.json()).toEqual({
        code: 'unavailable',
        message: 'the storage service has a problem',
      });
    });
    expect(lines.some((line) => line.includes('the password is wrong'))).toBe(true);
  });

  it('answers 503 while it has no keys, and finds them where it is told', async () => {
    const token = await issuer.token('alice', AUDIENCE);
    const capabilities = (url: string) =>
      fetch(`${url}/v1/capabilities`, { headers: { authorization: `Bearer ${token}` } });
    const nowhere = { keys: 'http://127.0.0.1:9/keys' };
    await serve(
      new MemoryProvider(),
      async (url) => {
        expect((await capabilities(url)).status).toBe(503);
      },
      nowhere,
    );
    await serve(
      new MemoryProvider(),
      async (url) => {
        expect((await capabilities(url)).status).toBe(200);
      },
      { keys: `${issuer.issuer}/keys` },
    );
  });
});

describe("the storage server's audit records", () => {
  it('records writes and deletes by place, never by document or token', async () => {
    const token = await issuer.token('alice', AUDIENCE);
    const { records } = await serve(new MemoryProvider(), async (url) => {
      const desk = `${url}/v1/${toSegment('trading')}`;
      const ask = (method: string, path: string, headers: Record<string, string>) =>
        fetch(`${desk}/${path}`, {
          method,
          headers: { authorization: `Bearer ${token}`, ...headers },
          ...(method === 'PUT' ? { body: DOCUMENT } : {}),
        });
      const fresh = { 'if-none-match': '*' };
      const put = await ask('PUT', 'user/state/YQ', fresh);
      expect(put.status).toBe(204);
      const etag = { 'if-match': put.headers.get('etag') ?? '' };
      expect((await ask('DELETE', 'user/state/YQ', etag)).status).toBe(204);
      expect((await ask('PUT', 'team/state/YQ', fresh)).status).toBe(403);
      expect((await ask('PUT', 'user/state/YQ==', fresh)).status).toBe(400);
      const forged = { ...fresh, authorization: 'Bearer TOKENSECRET.a.b' };
      expect((await ask('PUT', 'user/state/YQ', forged)).status).toBe(401);
      expect((await ask('GET', 'user/state/YQ', {})).status).toBe(404);
    });
    expect(records.map(({ type }) => type)).toEqual([
      'storage.written',
      'storage.deleted',
      'storage.refused',
      'storage.refused',
      'storage.refused',
    ]);
    const [written, , team, malformed, unsigned] = records;
    expect(written).toMatchObject({
      outcome: 'success',
      service: { name: '@qordia/storage-server' },
      user: { issuer: issuer.issuer, id: 'alice' },
      desk: { id: 'trading' },
      storage: { scope: 'user', kind: 'state', key: 'a' },
    });
    expect(written?.hash).toBeUndefined();
    expect(team).toMatchObject({ outcome: 'failure', code: 'permission_denied' });
    expect(team?.storage?.scope).toBe('team');
    expect(malformed?.storage).toBeUndefined();
    expect(malformed?.user).toEqual({ issuer: issuer.issuer, id: 'alice' });
    expect(unsigned).toMatchObject({ code: 'unauthenticated' });
    expect([unsigned?.user, unsigned?.desk, unsigned?.storage]).toEqual([
      undefined,
      undefined,
      undefined,
    ]);
    const all = JSON.stringify(records);
    for (const secret of ['DOCSECRET', 'TOKENSECRET', token]) expect(all).not.toContain(secret);
  });
});

describe('a storage server whose audit records fail', () => {
  it('logs a record it cannot give, thrown or rejected, and goes on answering', async () => {
    let calls = 0;
    const audit = () => {
      calls += 1;
      if (calls === 1) throw new Error('the sink is full');
      return Promise.reject(new Error('the sink is full'));
    };
    const { lines } = await serve(
      new MemoryProvider(),
      async (url) => {
        const ask = () =>
          fetch(`${url}/v1/${toSegment('trading')}/user/state/YQ`, { method: 'PUT' });
        expect((await ask()).status).toBe(401);
        expect((await ask()).status).toBe(401);
      },
      { audit },
    );
    expect(lines.filter((line) => line.includes('the sink is full'))).toHaveLength(2);
  });
});
