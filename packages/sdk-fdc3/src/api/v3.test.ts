import type { Context } from '@finos/fdc3-context';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { answer } from '../core/agent.fixture';
import { QordiaMessaging } from '../core/messaging';
import { createDesktopAgent } from './v3';

const INSTRUMENT = { type: 'fdc3.instrument', id: { ticker: 'AAPL' } };

/**
 * An agent that answers each request at once and, right after it answers
 * `addContextListenerRequest`, broadcasts on that channel, all inside one `send`. The
 * agent's messages all arrive before the app runs again.
 */
function eagerAgent(messaging: () => QordiaMessaging) {
  const payloads = {
    getCurrentChannelRequest: { channel: null },
    addEventListenerRequest: { listenerUUID: 'e1' },
    getOrCreateChannelRequest: { channel: { id: 'trades', type: 'app' } },
    addContextListenerRequest: { listenerUUID: 'l1' },
  };
  return (json: string) => {
    answer(json, payloads, (message) => {
      messaging().receive(message);
    });
    if (json.includes('"addContextListenerRequest"')) {
      const event = { eventUuid: 'ev1', timestamp: new Date() };
      const broadcast = { channelId: 'trades', context: INSTRUMENT };
      messaging().receive({ type: 'broadcastEvent', meta: event, payload: broadcast } as never);
    }
  };
}

interface Sdk {
  QordiaMessaging: typeof QordiaMessaging;
  createDesktopAgent: typeof createDesktopAgent;
}

async function listenOnTrades(
  sdk: Sdk = { QordiaMessaging, createDesktopAgent },
): Promise<Context[]> {
  const heard: Context[] = [];
  const messaging: QordiaMessaging = new sdk.QordiaMessaging(
    { appId: 'chart', instanceId: 'c1' },
    eagerAgent(() => messaging),
  );
  const fdc3 = sdk.createDesktopAgent(messaging, () => Promise.resolve());
  await fdc3.connect();
  const trades = await fdc3.getOrCreateChannel('trades');
  await trades.addContextListener(null, (context) => heard.push(context));
  await vi.waitFor(
    () => {
      expect(heard).toHaveLength(1);
    },
    { timeout: 1000 },
  );
  return heard;
}

describe('delivery from the agent', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('reaches a listener added by the response just before', async () => {
    expect(await listenOnTrades()).toEqual([INSTRUMENT]);
  });

  it('still flows when the app fakes its timers', async () => {
    vi.useFakeTimers();
    expect(await listenOnTrades()).toEqual([INSTRUMENT]);
  });

  it('still flows when the timers were faked before the SDK loaded', async () => {
    vi.useFakeTimers();
    vi.resetModules();
    const sdk = { ...(await import('../core/messaging')), ...(await import('./v3')) };
    expect(await listenOnTrades(sdk)).toEqual([INSTRUMENT]);
  });
});
