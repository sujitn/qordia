import type { Context } from '@finos/fdc3-context';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { createDesktopAgent } from './agent';
import { QordiaMessaging } from './messaging';

const NO_RESOLVER = {
  connect: () => Promise.resolve(),
  disconnect: () => Promise.resolve(),
  chooseIntent: () => Promise.resolve(),
};

interface Request {
  type: string;
  meta: { requestUuid: string };
  payload: Record<string, unknown>;
}

const INSTRUMENT = { type: 'fdc3.instrument', id: { ticker: 'AAPL' } };

/**
 * An agent that answers each request at once and, right after it answers
 * `addContextListenerRequest`, broadcasts on that channel, all inside one `send`. The
 * agent's messages all arrive before the app runs again.
 */
function eagerAgent(messaging: () => QordiaMessaging) {
  let n = 0;
  const meta = (request: Request) => ({
    requestUuid: request.meta.requestUuid,
    responseUuid: `r${String(++n)}`,
    timestamp: new Date(),
  });
  const payloads: Record<string, Record<string, unknown>> = {
    getCurrentChannelRequest: { channel: null },
    addEventListenerRequest: { listenerUUID: 'e1' },
    getOrCreateChannelRequest: { channel: { id: 'trades', type: 'app' } },
    addContextListenerRequest: { listenerUUID: 'l1' },
  };
  return (json: string) => {
    const request = JSON.parse(json) as Request;
    const type = request.type.replace(/Request$/, 'Response');
    const payload = payloads[request.type] ?? {};
    messaging().receive({ type, meta: meta(request), payload } as never);
    if (request.type === 'addContextListenerRequest') {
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
  const fdc3 = sdk.createDesktopAgent(messaging, NO_RESOLVER);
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
    const sdk = { ...(await import('./messaging')), ...(await import('./agent')) };
    expect(await listenOnTrades(sdk)).toEqual([INSTRUMENT]);
  });
});
