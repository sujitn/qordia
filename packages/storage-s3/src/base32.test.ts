import { randomInt } from 'node:crypto';

import { describe, expect, it } from 'vitest';

import { decode, encode } from './base32';

const byUtf8 = (a: string, b: string) => Buffer.compare(Buffer.from(a), Buffer.from(b));

/** Text of up to 12 characters, from all over Unicode but its surrogates. */
function text(): string {
  const length = randomInt(13);
  const points = Array.from({ length }, () => {
    const point = randomInt(0x10ffff);
    return point >= 0xd800 && point < 0xe000 ? point - 0x800 : point;
  });
  return String.fromCodePoint(...points);
}

describe('base32hex', () => {
  it('encodes as RFC 4648 does', () => {
    expect(['', 'f', 'fo', 'foo', 'foob', 'fooba', 'foobar'].map(encode)).toEqual([
      '',
      'CO',
      'CPNG',
      'CPNMU',
      'CPNMUOG',
      'CPNMUOJ1',
      'CPNMUOJ1E8',
    ]);
  });

  it('gives back what it encoded, and sorts as the bytes do', () => {
    const texts = Array.from({ length: 2_000 }, text);
    for (const it of texts) {
      expect(decode(encode(it))).toBe(it);
    }
    const sorted = [...texts].sort(byUtf8);
    expect(sorted.map(encode)).toEqual(sorted.map(encode).sort());
  });

  it('refuses what is not base32hex', () => {
    expect(() => decode('CO/')).toThrow('is not base32hex');
  });
});
