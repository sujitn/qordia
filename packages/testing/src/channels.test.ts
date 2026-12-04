import type { DesktopAgent } from '@finos/fdc3-standard';
import { describe, expect, it, vi } from 'vitest';

import { createDesk } from './index';
import { type Context, instrument, manifest } from './manifest.fixture';
const contact: Context = { type: 'fdc3.contact', id: { email: 'ada@acme.example' } };

async function twoApps(): Promise<{ blotter: DesktopAgent; chart: DesktopAgent }> {
  const desk = await createDesk(manifest);
  const { fdc3: blotter } = await desk.connect('blotter');
  const { fdc3: chart } = await desk.connect('chart');
  return { blotter, chart };
}

/** Collects what a listener hears. */
function heard(): { contexts: Context[]; handler: (context: Context) => void } {
  const contexts: Context[] = [];
  return { contexts, handler: (context) => contexts.push(context) };
}

/** Lets every message in flight arrive. */
async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 20));
}

describe('user channels', () => {
  it('lists the eight FDC3 channels', async () => {
    const { blotter } = await twoApps();
    const channels = await blotter.getUserChannels();
    expect(channels.map((c) => c.id)).toEqual(
      [1, 2, 3, 4, 5, 6, 7, 8].map((n) => `fdc3.channel.${String(n)}`),
    );
    expect(channels[0]).toMatchObject({
      type: 'user',
      displayMetadata: { name: 'Channel 1', color: 'red' },
    });
  });

  it('joins, reports and leaves the current channel', async () => {
    const { blotter } = await twoApps();
    await blotter.joinUserChannel('fdc3.channel.3');
    expect(await blotter.getCurrentChannel()).toMatchObject({ id: 'fdc3.channel.3', type: 'user' });
    await blotter.leaveCurrentChannel();
    expect(await blotter.getCurrentChannel()).toBeNull();
    await expect(blotter.joinUserChannel('nope')).rejects.toThrow('NoChannelFound');
  });
});

describe('listeners on user channels', () => {
  it('delivers a broadcast to listeners of its type on the same channel', async () => {
    const { blotter, chart } = await twoApps();
    await blotter.joinUserChannel('fdc3.channel.1');
    await chart.joinUserChannel('fdc3.channel.1');
    const instruments = heard();
    const contacts = heard();
    await chart.addContextListener('fdc3.instrument', instruments.handler);
    await chart.addContextListener('fdc3.contact', contacts.handler);
    await blotter.broadcast(instrument('AAPL'));
    await vi.waitFor(() => {
      expect(instruments.contexts).toEqual([instrument('AAPL')]);
    });
    await settle();
    expect(contacts.contexts).toEqual([]);
  });

  it('delivers numbers exactly as they were sent', async () => {
    const { blotter, chart } = await twoApps();
    await blotter.joinUserChannel('fdc3.channel.1');
    await chart.joinUserChannel('fdc3.channel.1');
    const prices = Array.from({ length: 200 }, (_, n) => (n * 1_234_567) / 7_000);
    const { contexts, handler } = heard();
    await chart.addContextListener('acme.prices', handler);
    await blotter.broadcast({ type: 'acme.prices', prices });
    await vi.waitFor(() => {
      expect(contexts).toEqual([{ type: 'acme.prices', prices }]);
    });
  });

  it('gives a new listener the current context of the channel it is on', async () => {
    const { blotter, chart } = await twoApps();
    await blotter.joinUserChannel('fdc3.channel.2');
    await blotter.broadcast(instrument('MSFT'));
    await chart.joinUserChannel('fdc3.channel.2');
    const { contexts, handler } = heard();
    await chart.addContextListener('fdc3.instrument', handler);
    await vi.waitFor(() => {
      expect(contexts).toEqual([instrument('MSFT')]);
    });
  });

  it('stops delivering after unsubscribe or leaving the channel', async () => {
    const { blotter, chart } = await twoApps();
    await blotter.joinUserChannel('fdc3.channel.1');
    await chart.joinUserChannel('fdc3.channel.1');
    const { contexts, handler } = heard();
    const listener = await chart.addContextListener(null, handler);
    await chart.leaveCurrentChannel();
    await blotter.broadcast(instrument('A'));
    await chart.joinUserChannel('fdc3.channel.1');
    await listener.unsubscribe();
    await blotter.broadcast(instrument('B'));
    await settle();
    // Joining hands the listener the channel's current context, A, before it unsubscribes.
    expect(contexts).toEqual([instrument('A')]);
  });
});

describe('app channels', () => {
  it('carries contexts between the apps that share it', async () => {
    const { blotter, chart } = await twoApps();
    const sending = await blotter.getOrCreateChannel('trades');
    const receiving = await chart.getOrCreateChannel('trades');
    expect(receiving).toMatchObject({ id: 'trades', type: 'app' });
    const { contexts, handler } = heard();
    await receiving.addContextListener('fdc3.instrument', handler);
    await sending.broadcast(contact);
    await sending.broadcast(instrument('IBM'));
    await vi.waitFor(() => {
      expect(contexts).toEqual([instrument('IBM')]);
    });
    expect(await receiving.getCurrentContext()).toEqual(instrument('IBM'));
    expect(await receiving.getCurrentContext('fdc3.contact')).toEqual(contact);
    expect(await receiving.getCurrentContext('fdc3.order')).toBeNull();
  });

  it('says who sent each context and when, with what the sender added', async () => {
    const { blotter, chart } = await twoApps();
    const { appMetadata } = await blotter.getInfo();
    const source = { appId: 'blotter', instanceId: appMetadata.instanceId };
    const received = await chart.getOrCreateChannel('trades');
    const handler = vi.fn();
    await received.addContextListener(['fdc3.instrument', 'fdc3.contact'], handler);
    const added = { traceId: 't1', custom: { desk: 'FX' } };
    const sent = await blotter.getOrCreateChannel('trades');

    // FDC3's types leave `source` to the agent, but an app may pass on metadata it was given.
    await sent.broadcast(instrument('IBM'), { ...added, source: { appId: 'chart' } } as object);

    const metadata = { ...added, source, timestamp: expect.any(Date) as Date };
    await vi.waitFor(() => {
      expect(handler).toHaveBeenCalledWith(instrument('IBM'), metadata);
    });
    const current = await received.getCurrentContextWithMetadata();
    expect(current).toEqual({ context: instrument('IBM'), metadata });
  });

  it('can be cleared, which its listeners hear of', async () => {
    const { blotter, chart } = await twoApps();
    const trades = await blotter.getOrCreateChannel('trades');
    const cleared = vi.fn();
    await (await chart.getOrCreateChannel('trades')).addEventListener('contextCleared', cleared);
    await (
      await chart.getOrCreateChannel('news')
    ).addEventListener('contextCleared', () => {
      throw new Error('another channel');
    });
    await trades.broadcast(instrument('IBM'));

    await trades.clearContext('fdc3.instrument');

    expect(await trades.getCurrentContext()).toBeNull();
    await vi.waitFor(() => {
      expect(cleared).toHaveBeenCalledTimes(1);
    });
    expect(cleared.mock.calls[0]?.[0]).toMatchObject({
      details: { channelId: 'trades', contextType: 'fdc3.instrument' },
    });
  });
});

describe('private channels', () => {
  it('belongs to the app that created it', async () => {
    const { blotter } = await twoApps();
    const channel = await blotter.createPrivateChannel();
    expect(channel.type).toBe('private');
    await channel.broadcast(instrument('AAPL'));
    expect(await channel.getCurrentContext()).toEqual(instrument('AAPL'));
    await expect(blotter.getOrCreateChannel(channel.id)).rejects.toThrow('AccessDenied');
    await channel.disconnect();
    await expect(channel.getCurrentContext()).rejects.toThrow('NoChannelFound');
  });
});
