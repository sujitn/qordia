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
});
