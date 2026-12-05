import { fileURLToPath } from 'node:url';

import { describe, expect, it } from 'vitest';

import { MemoryProvider } from '@qordia/storage-provider-kit';

import { loadProvider } from './load';

const fixture = fileURLToPath(new URL('fixtures/provider.fixture.ts', import.meta.url));

describe('loadProvider', () => {
  it('keeps documents in memory for `memory`', async () => {
    expect(await loadProvider('memory', {})).toBeInstanceOf(MemoryProvider);
  });

  it("makes a module's provider from the environment", async () => {
    expect(await loadProvider(fixture, { FIXTURE: 'yes' })).toBeInstanceOf(MemoryProvider);
    await expect(loadProvider(fixture, {})).rejects.toThrow('FIXTURE is not set');
  });

  it('refuses a package with no provider as its default export', async () => {
    await expect(loadProvider('@qordia/storage-provider-kit', {})).rejects.toThrow(
      'has no provider as its default export',
    );
  });
});
