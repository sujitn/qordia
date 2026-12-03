// @vitest-environment happy-dom
import { connection } from '@qordia/protocol';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

/** Every command the page called. */
let commands: string[] = [];

beforeEach(() => {
  commands = [];
  vi.resetModules();
  vi.stubGlobal('QORDIA_IDENTITY', { appId: 'chart', instanceId: 'c1' });
  vi.stubGlobal('__TAURI_INTERNALS__', {
    transformCallback: () => 1,
    invoke: (command: string) => {
      commands.push(command);
      return Promise.resolve('answered');
    },
  });
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('the preload', () => {
  it('gives the page its connection and window.fdc3, and joins once the DOM has loaded', async () => {
    vi.spyOn(document, 'readyState', 'get').mockReturnValue('loading');
    await import('./preload');

    expect(await connection.invoke('list_windows')).toBe('answered');
    expect(window.fdc3).toBeDefined();
    expect(commands).toEqual(['plugin:qordia|list_windows']);

    document.dispatchEvent(new Event('DOMContentLoaded'));
    await vi.waitFor(() => {
      expect(commands).toContain('plugin:qordia|fdc3_connect');
    });
  });

  it('joins at once in a page that has loaded', async () => {
    await import('./preload');

    await vi.waitFor(() => {
      expect(commands).toContain('plugin:qordia|fdc3_connect');
    });
  });
});
