import { Limit, toSegment } from '@qordia/protocol/storage';

import { etagOf, expect, path } from './http';
import { type Check, create, document, each } from './service';

/** A document of `bytes` bytes of UTF-8, as compact as JSON is, mostly of two bytes each. */
function sized(bytes: number): string {
  const fill = bytes - Buffer.byteLength(document(''));
  return document('é'.repeat(Math.floor(fill / 2)) + 'a'.repeat(fill % 2));
}

/** A value of `levels` arrays, each in the one around it. */
function nested(levels: number): unknown {
  let value: unknown = [];
  for (let level = 1; level < levels; level += 1) {
    value = [value];
  }
  return value;
}

/** Checks of the limits of URLs, documents and places. */
export const LIMITS: Readonly<Record<string, Check>> = {
  'refuses malformed URLs': async (context) => {
    const desk = toSegment(context.desk);
    const at = (key: string) => `v1/${desk}/user/state/${key}`;
    const tooLong = 'é'.repeat(Limit.keyBytes / 2 + 1);
    const malformed = [
      at('YQ=='),
      at('_w'),
      ...[
        '.',
        '..',
        ' a',
        'a ',
        `${String.fromCharCode(0xa0)}a`,
        `a${String.fromCharCode(7)}`,
        tooLong,
      ].map((key) => at(toSegment(key))),
      `v1/${toSegment('a b')}/user/state/YQ`,
      `v1/${toSegment('é')}/user/state/YQ`,
      `v1/${toSegment('d'.repeat(Limit.deskLength + 1))}/user/state/YQ`,
      `v1/${desk}/machine/state/YQ`,
      `v1/${desk}/user/sensitive/YQ`,
      `v1/${desk}/user/state?after=YQ==`,
    ];
    for (const url of malformed) {
      expect(await context.call('GET', url), 400, 'invalid_input');
    }
    const longest = path('d'.repeat(Limit.deskLength), 'user', 'state', tooLong.slice(1));
    // A byte order mark is no white space, nor a control character.
    const marked = path(context.desk, 'user', 'state', `${String.fromCharCode(0xfeff)}a`);
    for (const url of [longest, marked]) {
      expect(await context.call('GET', url), 404, 'not_found');
    }
  },

  'refuses documents that are too long, too deep or malformed': async (context) => {
    const put = (key: string, body: string) =>
      context.call('PUT', path(context.desk, 'user', 'state', key), {
        headers: { 'if-none-match': '*' },
        body,
      });
    expect(await put('longest', sized(Limit.bodyBytes)), 204);
    expect(await put('too-long', sized(Limit.bodyBytes + 1)), 413, 'limit_exceeded');
    expect(await put('deepest', document(nested(Limit.valueDepth))), 204);
    // A body as it is sent.
    const raw = (at: string, value: string) =>
      `{"revision":{"at":${at},"by":"c"},"value":${value}}`;
    expect(await put('widest', document(Array<number>(Limit.bodyBytes / 4).fill(0))), 204);
    expect(await put('too-deep', document(nested(Limit.valueDepth + 1))), 413, 'limit_exceeded');
    // Desks read `value` to 126 levels below the document, and skip other members, however deep.
    const levels = (n: number) => JSON.stringify(nested(n));
    expect(await put('unreadably-deep', raw('1', levels(127))), 400, 'invalid_input');
    expect(await put('deep-other', raw('1', `1,"other":${levels(200)}`)), 204);
    expect(await put('no-json', '{'), 400, 'invalid_input');
    expect(await put('no-document', '{"value":1}'), 400, 'invalid_input');
    // What a desk cannot read, though `JSON.parse` can.
    const unreadable = [
      raw('1.0', '1'),
      raw('9223372036854775808', '1'),
      raw('1', '1e400'),
      raw('1', '"\\ud800"'),
      raw('1', '{"\\udc00":1}'),
      raw('-0', '1'),
      raw('1.5,"at":1', '1'),
      raw('1', '1,"value":2'),
      raw('1', '1,"\\u0076alue":2'),
      raw('1', '1,"revision":{"at":1,"by":"c"}'),
    ];
    for (const body of unreadable) {
      expect(await put('unreadable', body), 400, 'invalid_input');
    }
    expect(await put('least-at', raw('-9223372036854775808', '1')), 204);
    // Desks read the value as any JSON.
    expect(await put('any-value', raw('1', '{"at":1.5,"a":1,"a":2}')), 204);
  },

  'holds only so many documents in a place': async (context) => {
    const at = (key: string) => path(context.desk, 'user', 'settings', key);
    const first = await create(context, at('k0'));
    const keys = [...Array(Limit.documentsPerPlace - 1).keys()].map((n) => `k${String(n + 1)}`);
    await each(keys, (key) => create(context, at(key)));
    const more = { headers: { 'if-none-match': '*' }, body: document(1) };
    expect(await context.call('PUT', at('more'), more), 413, 'limit_exceeded');
    const replace = { headers: { 'if-match': first }, body: document(2) };
    etagOf(await context.call('PUT', at('k0'), replace));
  },
};
