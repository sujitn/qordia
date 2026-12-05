import { deepEqual, equal, notEqual, ok } from 'node:assert/strict';

import { Limit, isCapabilities, isStateDocument, toSegment } from '@qordia/protocol/storage';

import { type Answer, etagOf, expect, path } from './http';
import { type Check, create, document, each, pageOf } from './service';

/** In the byte order of their UTF-8, which is not that of their UTF-16. */
const ORDERED = ['!', 'A', 'B', 'a', 'b', 'é', '\uffff', '😀'];

/** The claims of `token`, with the signature of `other`. */
function tampered(token: string, other: string): string {
  return `${token.slice(0, token.lastIndexOf('.'))}${other.slice(other.lastIndexOf('.'))}`;
}

/** The revision and value of the document in `answer`, which is all that services keep. */
function kept(answer: Answer) {
  expect(answer, 200);
  const found: unknown = JSON.parse(answer.text);
  ok(isStateDocument(found), `${answer.text.slice(0, 200)} is no document`);
  return { revision: found.revision, value: found.value };
}

/** How many desks change one document at once. */
const RACERS = 8;

const byUtf8 = (a: string, b: string) => Buffer.compare(Buffer.from(a), Buffer.from(b));

/** Checks of documents, and who may read and change them. */
export const DOCUMENTS: Readonly<Record<string, Check>> = {
  'refuses requests without a good token, before anything else': async (context) => {
    const at = path(context.desk, 'user', 'state', 'k');
    for (const token of [
      null,
      'not-a-token',
      tampered(context.token, context.otherToken),
      ...context.badTokens,
    ]) {
      expect(await context.call('GET', at, { token }), 401, 'unauthenticated');
    }
    const malformed = `v1/${toSegment(context.desk)}/machine/state/YQ==`;
    for (const at of ['v1/capabilities', malformed]) {
      expect(await context.call('GET', at, { token: null }), 401, 'unauthenticated');
    }
  },

  'says what it can do': async (context) => {
    const answer = await context.call('GET', 'v1/capabilities');
    expect(answer, 200);
    const capabilities: unknown = JSON.parse(answer.text);
    ok(isCapabilities(capabilities), `${answer.text} is no capabilities`);
    ok(capabilities.id.length > 0, 'the id is empty');
  },

  'creates, reads, replaces and removes a document': async (context) => {
    const at = path(context.desk, 'user', 'state', 'k');
    const first = await create(context, at, document(1));
    const read = await context.call('GET', at);
    equal(etagOf(read), first);
    deepEqual(kept(read), { revision: { at: 1, by: 'conformance' }, value: 1 });
    const replaced = await context.call('PUT', at, {
      headers: { 'if-match': first },
      body: document(2),
    });
    expect(replaced, 204);
    const second = etagOf(replaced);
    notEqual(second, first, 'two versions have one ETag');
    equal(etagOf(await context.call('GET', at)), second);
    expect(await context.call('DELETE', at, { headers: { 'if-match': second } }), 204);
    expect(await context.call('GET', at), 404, 'not_found');
  },

  'changes a document only as the one that the desk knows': async (context) => {
    const at = path(context.desk, 'user', 'state', 'k');
    const put = (where: string, headers: Record<string, string> = {}) =>
      context.call('PUT', where, { headers, body: document(2) });
    expect(await put(at), 428, 'invalid_input');
    const etag = await create(context, at);
    expect(await put(at, { 'if-none-match': '*' }), 412, 'conflict');
    const missing = path(context.desk, 'user', 'state', 'missing');
    expect(await put(missing, { 'if-match': etag }), 412, 'conflict');
    const replaced = etagOf(await put(at, { 'if-match': etag }));
    expect(await put(at, { 'if-match': etag }), 412, 'conflict');
    expect(await context.call('DELETE', at, { headers: { 'if-match': etag } }), 412, 'conflict');
    expect(await context.call('DELETE', at), 428, 'invalid_input');
    equal(etagOf(await context.call('GET', at)), replaced);
  },

  'lets one desk win when many change a document at once': async (context) => {
    const at = path(context.desk, 'user', 'state', 'k');
    // Each racer sends other bytes than any before, as an ETag may be a hash of them.
    const race = async (headers: Record<string, string>, from: number) => {
      const racers = Array.from({ length: RACERS }, (_, n) =>
        context.call('PUT', at, { headers, body: document(from + n) }),
      );
      const statuses = (await Promise.all(racers)).map(({ status }) => status);
      deepEqual(
        statuses.sort((a, b) => a - b),
        [204, ...Array<number>(RACERS - 1).fill(412)],
      );
    };
    await race({ 'if-none-match': '*' }, 0);
    await race({ 'if-match': etagOf(await context.call('GET', at)) }, RACERS);
  },

  'keeps what desks send, older or newer, as desks decide which wins': async (context) => {
    const at = path(context.desk, 'user', 'workspace', 'w');
    const newer = { revision: { at: 200, by: 'b' }, value: { schemaVersion: 2, more: [1, 'é'] } };
    const older = { revision: { at: 100, by: 'a' }, value: { schemaVersion: 1 } };
    const etag = await create(context, at, JSON.stringify(newer));
    deepEqual(kept(await context.call('GET', at)), newer);
    const body = JSON.stringify(older);
    expect(await context.call('PUT', at, { headers: { 'if-match': etag }, body }), 204);
    deepEqual(kept(await context.call('GET', at)), older);
  },

  'lists keys in the byte order of UTF-8, a page at a time': async (context) => {
    const numbered = [...Array(Limit.documentsPerPage).keys()].map((n) => `k${String(n)}`);
    const keys = [...ORDERED, ...numbered];
    const etags = new Map<string, string>();
    await each(keys, async (key) => {
      etags.set(key, await create(context, path(context.desk, 'user', 'state', key)));
    });
    const place = path(context.desk, 'user', 'state');
    const first = pageOf(await context.call('GET', place));
    equal(first.documents.length, Limit.documentsPerPage);
    equal(first.next, first.documents.at(-1)?.key);
    const after = `${place}?after=${toSegment(String(first.next))}`;
    const second = pageOf(await context.call('GET', after));
    equal(second.next, undefined);
    const listed = [...first.documents, ...second.documents];
    deepEqual(
      listed.map(({ key }) => key),
      [...keys].sort(byUtf8),
    );
    ok(
      listed.every(({ key, etag }) => etags.get(key) === etag),
      'a list has another ETag',
    );
  },

  'keeps users apart, whatever the URL says': async (context) => {
    const at = path(context.desk, 'user', 'state', 'k');
    const etag = await create(context, at, document('mine'));
    const other = { token: context.otherToken };
    expect(await context.call('GET', at, other), 404, 'not_found');
    deepEqual(
      pageOf(await context.call('GET', path(context.desk, 'user', 'state'), other)).documents,
      [],
    );
    const headers = { 'if-match': etag };
    expect(
      await context.call('PUT', at, { ...other, headers, body: document('theirs') }),
      412,
      'conflict',
    );
    expect(await context.call('DELETE', at, { ...other, headers }), 412, 'conflict');
    await create(context, at, document('theirs'), context.otherToken);
    const mine = await context.call('GET', at);
    equal(etagOf(mine), etag);
    equal(kept(mine).value, 'mine');
  },

  "keeps the team's documents read-only": async (context) => {
    const at = path(context.desk, 'team', 'workspace', 'w');
    const body = document(1);
    const create = { headers: { 'if-none-match': '*' }, body };
    expect(await context.call('PUT', at, create), 403, 'permission_denied');
    expect(
      await context.call('DELETE', at, { headers: { 'if-match': '"1"' } }),
      403,
      'permission_denied',
    );
    pageOf(await context.call('GET', path(context.desk, 'team', 'workspace')));
  },
};
