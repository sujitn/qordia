import type { DeskEvent } from '@qordia/protocol';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { type Broadcast, type Verdict, createInterceptors } from './interceptors';
import { fakePage } from './page.fixture';

const source = { appId: 'blotter', instanceId: 'b1' };
const context = { type: 'fdc3.instrument', id: { ticker: 'IBM' } };
const metadata = { source, timestamp: '2026-12-07T09:00:00.000Z', traceId: 't1' };
const requested = (id: number, interceptor = 'acme.audit.broadcasts'): DeskEvent => ({
  type: 'interception.requested',
  id,
  interceptor,
  channelId: 'fdc3.channel.1',
  context,
  metadata,
});
const answers = (calls: [string, unknown][]) =>
  calls.filter(([command]) => command === 'answer_interceptor').map(([, args]) => args);

afterEach(() => {
  vi.restoreAllMocks();
});

describe('ctx.interceptors.handle', () => {
  it('asks the handler about each broadcast for its interceptor, and answers with its verdict', async () => {
    const { connection, calls, hear } = fakePage();
    const unexplained = { action: 'block' } as unknown as Verdict;
    const verdicts: Verdict[] = [
      { action: 'pass' },
      { action: 'block', reason: 'closed' },
      unexplained,
    ];
    const handler = vi.fn<(broadcast: Broadcast) => Verdict>(
      () => verdicts.shift() ?? { action: 'pass' },
    );
    const listener = await createInterceptors(connection).handle('acme.audit.broadcasts', handler);

    hear(requested(1));
    hear(requested(2, 'acme.guard.broadcasts'));
    hear(requested(3));
    hear(requested(4));
    await vi.waitFor(() => {
      expect(answers(calls)).toHaveLength(3);
    });
    expect(handler.mock.calls[0]?.[0]).toEqual({
      source,
      channelId: 'fdc3.channel.1',
      context,
      metadata,
    });
    expect(answers(calls)).toEqual([
      { id: 1, block: null },
      { id: 3, block: 'closed' },
      { id: 4, block: '' },
    ]);

    await listener.unsubscribe();
    expect(calls.filter(([command]) => command === 'listen_interceptor')).toEqual([
      ['listen_interceptor', { interceptor: 'acme.audit.broadcasts', listening: true }],
      ['listen_interceptor', { interceptor: 'acme.audit.broadcasts', listening: false }],
    ]);
  });

  it('lets the broadcast through when the handler fails', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const { connection, calls, hear } = fakePage();
    await createInterceptors(connection).handle('acme.audit.broadcasts', () =>
      Promise.reject(new Error('no disk')),
    );

    hear(requested(4));
    await vi.waitFor(() => {
      expect(answers(calls)).toEqual([{ id: 4, block: null }]);
    });
    expect(console.error).toHaveBeenCalledOnce();
  });
});
