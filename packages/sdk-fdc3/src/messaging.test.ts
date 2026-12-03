import type { BrowserTypes } from '@finos/fdc3-schema';
import type { RegisterableListener } from '@finos/fdc3-agent-proxy';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { QordiaMessaging } from './messaging';

describe('QordiaMessaging', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('gives each listener the message even when another one throws', async () => {
    const report = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const messaging = new QordiaMessaging({ appId: 'chart', instanceId: 'c1' }, () => undefined);
    const heard: string[] = [];
    const listener = (id: string, action: () => void): RegisterableListener =>
      ({ id, filter: () => true, action }) as unknown as RegisterableListener;
    messaging.register(
      listener('first', () => {
        throw new Error('handler failed');
      }),
    );
    messaging.register(listener('second', () => heard.push('second')));

    messaging.receive({ type: 'heartbeatEvent' } as BrowserTypes.HeartbeatEvent);

    await vi.waitFor(() => {
      expect(heard).toEqual(['second']);
    });
    expect(report).toHaveBeenCalledOnce();
  });

  it('sends in order, and reports a message the agent refuses instead of rejecting', async () => {
    const sent: string[] = [];
    const report = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const messaging = new QordiaMessaging({ appId: 'blotter', instanceId: 'b1' }, (json) => {
      const { type } = JSON.parse(json) as { type: string };
      if (type === 'broadcastRequest') {
        throw new Error('refused');
      }
      sent.push(type);
    });
    const request = (type: string) =>
      ({ type, meta: messaging.createMeta(), payload: {} }) as BrowserTypes.AppRequestMessage;

    await Promise.all(
      ['getInfoRequest', 'broadcastRequest', 'getCurrentChannelRequest'].map((type) =>
        messaging.post(request(type)),
      ),
    );

    expect(sent).toEqual(['getInfoRequest', 'getCurrentChannelRequest']);
    expect(report).toHaveBeenCalledOnce();
  });
});
