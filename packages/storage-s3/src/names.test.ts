import { randomInt } from 'node:crypto';

import { describe, expect, it } from 'vitest';

import { Limit } from '@qordia/protocol/storage';
import { longestNamespace } from '@qordia/storage-provider-kit';

import { PREFIX_BYTES, locationOf, objectName } from './names';

const byUtf8 = (a: string, b: string) => Buffer.compare(Buffer.from(a), Buffer.from(b));

/** Text of 145 to 165 bytes, whose name has one part or two, as a part holds 156 bytes. */
function text(): string {
  const tail = Array.from({ length: randomInt(6) }, () => (randomInt(2) === 0 ? 'a' : 'b'));
  return 'a'.repeat(randomInt(145, 160)) + tail.join('');
}

describe('object names', () => {
  it('sort as their namespaces and keys do, and give them back', () => {
    const pairs = Array.from({ length: 2_000 }, () => [text(), text()] as const);
    const sorted = [...pairs].sort(([a, b], [c, d]) => byUtf8(a, c) || byUtf8(b, d));
    const names = sorted.map(([namespace, key]) => objectName('p/', namespace, key));
    expect([...names].sort()).toEqual(names);
    for (const [i, name] of names.entries()) {
      const [namespace, key] = sorted[i] ?? [];
      expect(locationOf('p/', name)).toEqual({ namespace, key });
    }
  });

  it('fit in S3, with no part longer than MinIO takes, and none the folder of another', () => {
    const prefix = 'p'.repeat(PREFIX_BYTES);
    const name = objectName(prefix, 'n'.repeat(longestNamespace), 'k'.repeat(Limit.keyBytes));
    expect(Buffer.byteLength(name)).toBeLessThanOrEqual(1024);
    const parts = name.split('/');
    expect(Math.max(...parts.map((part) => part.length))).toBeLessThanOrEqual(255);
    expect(parts.filter((part) => part.endsWith('-'))).toHaveLength(2);
    expect(name.endsWith('-')).toBe(true);
  });
});
