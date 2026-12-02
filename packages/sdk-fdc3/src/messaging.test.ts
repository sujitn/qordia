import type { BrowserTypes } from '@finos/fdc3-schema';
import { describe, expect, it, vi } from 'vitest';

import { QordiaMessaging } from './messaging';

describe('QordiaMessaging', () => {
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
    report.mockRestore();
  });
});
