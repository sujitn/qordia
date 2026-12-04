import type { AppMetadata, DesktopAgent } from '@finos/fdc3-standard';
import { describe, expect, it, vi } from 'vitest';

import { createDesk } from './index';
import { instrument, manifest } from './manifest.fixture';

describe('intents', () => {
  it('finds the apps that handle an intent, then the instances listening for it', async () => {
    const desk = await createDesk(manifest);
    const { fdc3: blotter } = await desk.connect('blotter');
    const { fdc3: chart } = await desk.connect('chart');

    const declared = await blotter.findIntent('ViewChart', instrument('AAPL'));
    expect(declared.intent).toEqual({ name: 'ViewChart', displayName: 'View Chart' });
    expect(declared.apps.map((app) => app.appId)).toEqual(['chart']);

    await chart.addIntentListener('ViewChart', () => undefined);
    const { appMetadata } = await chart.getInfo();
    const listening = await blotter.findIntent('ViewChart');
    expect(listening.apps.map((app) => app.instanceId)).toEqual([
      undefined,
      appMetadata.instanceId,
    ]);
    const byContext = await blotter.findIntentsByContext(instrument('AAPL'));
    expect(byContext.map((appIntent) => appIntent.intent.name)).toEqual(['ViewChart']);
    await expect(blotter.findIntent('ViewNews')).rejects.toThrow('NoAppsFound');
  });

  it('raises an intent at the one app that handles it, and returns its result', async () => {
    const desk = await createDesk(manifest, {
      onLaunch: async (_appId, { fdc3 }) => {
        await fdc3.addIntentListener('ViewChart', (context) =>
          Promise.resolve({ ...context, name: 'Apple' }),
        );
      },
    });
    const { fdc3: blotter } = await desk.connect('blotter');

    const resolution = await blotter.raiseIntent('ViewChart', instrument('AAPL'));

    expect(resolution.source.appId).toBe('chart');
    expect(await resolution.getResult()).toEqual({ ...instrument('AAPL'), name: 'Apple' });
    const { source, timestamp } = await resolution.getResultMetadata();
    expect(source).toEqual(resolution.source);
    expect(timestamp).toBeInstanceOf(Date);
  });

  it('may be raised at running windows only, and with no context', async () => {
    const desk = await createDesk(manifest);
    const { fdc3: blotter } = await desk.connect('blotter');
    const raise = () => blotter.raiseIntent('ShowDesk', null, { appId: 'chart' }, false);
    await expect(raise()).rejects.toThrow();

    const { fdc3: chart } = await desk.connect('chart');
    const handler = vi.fn();
    await chart.addIntentListener('ShowDesk', handler);
    await raise();

    await vi.waitFor(() => {
      expect(handler).toHaveBeenCalledWith({ type: 'fdc3.nothing' }, expect.anything());
    });
  });
});

describe('the resolver', () => {
  it('is asked when several instances handle an intent', async () => {
    const desk = await createDesk(manifest);
    const { fdc3: blotter } = await desk.connect('blotter');
    for (const { fdc3: chart } of [await desk.connect('chart'), await desk.connect('chart')]) {
      await chart.addIntentListener('ViewChart', () => undefined);
    }

    // Without `chooseIntent`, the user cancels every choice.
    await expect(blotter.raiseIntent('ViewChart', instrument('AAPL'))).rejects.toThrow(
      'UserCancelledResolution',
    );
  });

  it("raises the intent again at the user's pick: a running instance, or a new one", async () => {
    let pick: (apps: AppMetadata[]) => AppMetadata | undefined = () => undefined;
    const heard: string[] = [];
    const listen = async (fdc3: DesktopAgent) => {
      const { appMetadata } = await fdc3.getInfo();
      await fdc3.addIntentListener('ViewChart', () => {
        heard.push(appMetadata.instanceId ?? '');
      });
      return appMetadata.instanceId;
    };
    const desk = await createDesk(manifest, {
      onLaunch: async (_appId, { fdc3 }) => {
        await listen(fdc3);
      },
      chooseIntent: ([options]) => {
        const appId = options && pick(options.apps);
        return Promise.resolve(appId && { intent: options.intent.name, appId });
      },
    });
    const { fdc3: blotter } = await desk.connect('blotter');
    await listen((await desk.connect('chart')).fdc3);
    const second = await listen((await desk.connect('chart')).fdc3);

    pick = (apps) => apps.find((app) => app.instanceId === second);
    const atRunning = await blotter.raiseIntent('ViewChart', instrument('AAPL'));
    expect(atRunning.source.instanceId).toBe(second);

    pick = (apps) => apps.find((app) => app.instanceId === undefined);
    const atNew = await blotter.raiseIntent('ViewChart', instrument('MSFT'));
    expect(atNew.source.appId).toBe('chart');
    expect([second, undefined]).not.toContain(atNew.source.instanceId);
    await vi.waitFor(() => {
      expect(heard).toEqual([second, atNew.source.instanceId]);
    });
  });
});
