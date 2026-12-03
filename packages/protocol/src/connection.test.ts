import { afterEach, describe, expect, it, vi } from 'vitest';

import { type Ipc, connection, createConnection, installConnection } from './connection';
import type { WindowEvent } from './generated/index';

const closed = { type: 'app.closed' } as WindowEvent;

/** A runtime whose calls answer with `{ command, args }`, and whose events `send` passes on. */
function runtime(
  invoke = vi.fn((command: string, args?: unknown) => Promise.resolve({ command, args })),
) {
  let send: (event: unknown) => void = () => undefined;
  const channel = (onMessage: (message: unknown) => void): string => {
    send = onMessage;
    return 'channel';
  };
  const ipc: Ipc = { invoke: invoke as Ipc['invoke'], channel };
  return {
    invoke,
    connection: createConnection(ipc),
    send: (event: unknown) => {
      send(event);
    },
  };
}

describe('createConnection', () => {
  it('shares one event channel between the watchers, even after one fails', async () => {
    const report = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const { connection: page, invoke, send } = runtime();
    const [first, second] = [vi.fn(), vi.fn()];
    await page.watch(() => {
      throw new Error('a bug in the app');
    });
    const listener = await page.watch(first);
    await page.watch(second);

    send(closed);
    await listener.unsubscribe();
    send(closed);

    expect(invoke.mock.calls).toEqual([['watch_events', { channel: 'channel' }]]);
    expect(first.mock.calls).toEqual([[closed]]);
    expect(second.mock.calls).toEqual([[closed], [closed]]);
    expect(report).toHaveBeenCalledTimes(2);
    report.mockRestore();
  });

  it('watches again after a subscription that failed', async () => {
    const invoke = vi.fn().mockRejectedValueOnce(new Error('gone')).mockResolvedValue(undefined);
    const { connection: page, send } = runtime(invoke);
    const heard = vi.fn();

    await expect(page.watch(heard)).rejects.toThrow('gone');
    send(closed);
    await page.watch(heard);
    send(closed);

    expect(heard).toHaveBeenCalledTimes(1);
  });
});

describe('connection', () => {
  afterEach(() => {
    Reflect.deleteProperty(globalThis, '__QORDIA__');
  });

  it("calls the runtime through the page's connection", async () => {
    const { connection: page, send } = runtime();
    installConnection(page);
    const heard = vi.fn();

    await connection.watch(heard);
    send(closed);

    expect(await connection.invoke('list_apps', { all: true })).toEqual({
      command: 'list_apps',
      args: { all: true },
    });
    expect(heard).toHaveBeenCalledWith(closed);
    expect(Object.keys(globalThis)).not.toContain('__QORDIA__');
  });

  it('is unavailable outside a Qordia window', async () => {
    await expect(connection.invoke('list_apps')).rejects.toMatchObject({ code: 'unavailable' });
  });
});
