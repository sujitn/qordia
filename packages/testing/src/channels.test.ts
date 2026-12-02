import type { ContextHandler, DesktopAgent } from '@finos/fdc3-standard';
import { describe, expect, it, vi } from 'vitest';

import { createDesk } from './index';
import { manifest } from './manifest.fixture';

type Context = Parameters<ContextHandler>[0];

const instrument = (ticker: string): Context => ({ type: 'fdc3.instrument', id: { ticker } });
const contact: Context = { type: 'fdc3.contact', id: { email: 'ada@acme.example' } };

async function twoApps(): Promise<{ blotter: DesktopAgent; chart: DesktopAgent }> {
  const desk = await createDesk(manifest);
  return { blotter: await desk.connect('blotter'), chart: await desk.connect('chart') };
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
