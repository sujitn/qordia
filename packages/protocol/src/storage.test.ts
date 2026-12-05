import { describe, expect, it } from 'vitest';

import {
  fromSegment,
  isCapabilities,
  isDocumentKind,
  isDocumentPage,
  isPlatformError,
  isStateDocument,
  toSegment,
} from './storage';

describe('storage', () => {
  it('checks documents by their schema', () => {
    const revision = { at: 1, by: 'desk' };
    expect(isStateDocument({ revision, value: { any: ['json'] } })).toBe(true);
    expect(isStateDocument({ revision, value: null, more: 1 })).toBe(true);
    expect(isStateDocument({ revision: { at: 1.5, by: 'desk' }, value: 1 })).toBe(false);
    expect(isStateDocument({ revision })).toBe(false);
    expect(isDocumentPage({ documents: [{ key: 'a', etag: '"1"' }], next: 'a' })).toBe(true);
    expect(isDocumentPage({ documents: [{ key: 'a' }] })).toBe(false);
    expect(isCapabilities({ id: 'one', live: true })).toBe(true);
  });

  it('knows the kinds and the error codes', () => {
    expect(isDocumentKind('theme')).toBe(true);
    expect(isDocumentKind('sensitive')).toBe(false);
    expect(isPlatformError({ code: 'conflict', message: 'stale' })).toBe(true);
    expect(isPlatformError({ code: 'stale', message: 'stale' })).toBe(false);
  });

  // As crates/qordia-workspace/src/segment.rs has them.
  it('spells each text one way in a segment', () => {
    expect(toSegment('app/chart/ü')).toBe('YXBwL2NoYXJ0L8O8');
    expect(fromSegment('YXBwL2NoYXJ0L8O8')).toBe('app/chart/ü');
    expect(fromSegment('Li4')).toBe('..');
    expect(fromSegment(toSegment('😀\uffff'))).toBe('😀\uffff');
    for (const other of ['Li4=', '+/8', 'L', 'Li5', '_w', 'Li 4']) {
      expect(fromSegment(other)).toBeUndefined();
    }
  });
});
