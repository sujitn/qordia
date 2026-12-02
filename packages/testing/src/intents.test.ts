import { describe, expect, it } from 'vitest';

import { createDesk } from './index';
import { instrument, manifest } from './manifest.fixture';

describe('intents', () => {
  it('finds the apps that handle an intent, then the instances listening for it', async () => {
    const desk = await createDesk(manifest);
    const blotter = await desk.connect('blotter');
    const chart = await desk.connect('chart');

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
      onLaunch: async (_appId, fdc3) => {
        await fdc3.addIntentListener('ViewChart', (context) =>
          Promise.resolve({ ...context, name: 'Apple' }),
        );
      },
    });
    const blotter = await desk.connect('blotter');

    const resolution = await blotter.raiseIntent('ViewChart', instrument('AAPL'));

    expect(resolution.source.appId).toBe('chart');
    expect(await resolution.getResult()).toEqual({ ...instrument('AAPL'), name: 'Apple' });
  });

  it('asks the resolver when several instances handle an intent', async () => {
    const desk = await createDesk(manifest);
    const blotter = await desk.connect('blotter');
    for (const chart of [await desk.connect('chart'), await desk.connect('chart')]) {
      await chart.addIntentListener('ViewChart', () => undefined);
    }

    // The test desk's resolver cancels every choice.
    await expect(blotter.raiseIntent('ViewChart', instrument('AAPL'))).rejects.toThrow(
      'UserCancelledResolution',
    );
  });
});
