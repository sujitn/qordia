// @vitest-environment happy-dom
import type { DesktopAgent, IntentResolution } from '@finos/fdc3-standard';
import type { ModuleManifest } from '@qordia/module';
import { createDesk } from '@qordia/testing';
import { afterEach, describe, expect, it, vi } from 'vitest';

import manifest from '../qordia-module.json';
import resolver from './index';

const listensFor = { ViewChart: { displayName: 'View Chart', contexts: ['fdc3.instrument'] } };
const charting = (appId: string, title: string) => ({
  appId,
  title,
  type: 'web' as const,
  details: { url: `${appId}/index.html` },
  interop: { intents: { listensFor } },
});
const desk: Parameters<typeof createDesk>[0] = {
  platform: { id: 'test', name: 'Test' },
  apps: [
    { appId: 'blotter', title: 'Blotter', type: 'web', details: { url: 'blotter/index.html' } },
    charting('chart', 'Chart'),
    charting('ladder', 'Ladder'),
  ],
};
const instrument = { type: 'fdc3.instrument', id: { ticker: 'AAPL' } };

/**
 * A desk with the resolver, where blotter and one chart are open, the chart listening for
 * `ViewChart`. `handled` lists which window handled each raise.
 */
async function resolving() {
  const handled: string[] = [];
  const started = await createDesk(desk, {
    modules: [{ manifest: manifest as ModuleManifest, definition: resolver }],
    onLaunch: async (appId, { fdc3 }) => {
      await fdc3.addIntentListener('ViewChart', () => {
        handled.push(`new ${appId}`);
      });
    },
  });
  const { fdc3: blotter } = await started.connect('blotter');
  const { fdc3: chart } = await started.connect('chart');
  await chart.addIntentListener('ViewChart', () => {
    handled.push('open chart');
  });
  return { desk: started, blotter, handled };
}

/** The choices the resolver shows, once it shows a choice other than `shown`. */
async function choices(shown: HTMLButtonElement[] = []): Promise<HTMLButtonElement[]> {
  let buttons: HTMLButtonElement[] = [];
  await vi.waitFor(() => {
    buttons = [...document.querySelectorAll<HTMLButtonElement>('.q-pick-list button')];
    expect(buttons.length).toBeGreaterThan(0);
    expect(buttons[0]).not.toBe(shown[0]);
  });
  return buttons;
}

const labels = (buttons: HTMLButtonElement[]) =>
  buttons.map((button) => [...button.children].map((part) => part.textContent).join(': '));

/** Picks the choice labelled `label`, and waits for the resolver to hide. */
async function pick(buttons: HTMLButtonElement[], label: string): Promise<void> {
  buttons[labels(buttons).indexOf(label)]?.click();
  await vi.waitFor(() => {
    expect(document.body.children).toHaveLength(0);
  });
}

/**
 * Raises `ViewChart` for the instrument from `blotter`. Resolves once the window picked has handled
 * it: the raise itself resolves as the intent is delivered, which may be before.
 */
async function raised(blotter: DesktopAgent, newInstance?: boolean): Promise<IntentResolution> {
  const resolution = await blotter.raiseIntent('ViewChart', instrument, undefined, newInstance);
  await resolution.getResult();
  return resolution;
}

afterEach(() => {
  document.body.replaceChildren();
  Reflect.deleteProperty(globalThis, 'fdc3');
  Reflect.deleteProperty(globalThis, '__QORDIA__');
});

describe('the intent resolver offers', () => {
  it('the open window and a new one of each app, and the pick handles the intent', async () => {
    const { blotter, handled } = await resolving();
    const raise = raised(blotter);

    const buttons = await choices();
    expect(labels(buttons)).toEqual([
      'Chart: View Chart · new window',
      'Ladder: View Chart · new window',
      'Chart: View Chart · window 1 · in use',
    ]);
    expect(document.activeElement).toBe(buttons[0]);
    await pick(buttons, 'Chart: View Chart · window 1 · in use');
    expect((await raise).source.appId).toBe('chart');
    expect(handled).toEqual(['open chart']);
  });

  it('only new windows when the raise asks for one', async () => {
    const { blotter, handled } = await resolving();
    const raise = raised(blotter, true);

    const buttons = await choices();
    expect(labels(buttons)).toEqual([
      'Chart: View Chart · new window',
      'Ladder: View Chart · new window',
    ]);
    await pick(buttons, 'Ladder: View Chart · new window');
    expect((await raise).source.appId).toBe('ladder');
    expect(handled).toEqual(['new ladder']);
  });

  it('only open windows that listen for the context, when the raise asks for one', async () => {
    const { desk: started, blotter, handled } = await resolving();
    const { fdc3: ladder } = await started.connect('ladder');
    await ladder.addIntentListenerWithContext('ViewChart', 'fdc3.contact', () => {
      handled.push('ladder for a contact');
    });
    const { fdc3: other } = await started.connect('ladder');
    await other.addIntentListenerWithContext('ViewChart', ['fdc3.instrument'], () => {
      handled.push('ladder for an instrument');
    });
    const raise = raised(blotter, false);

    const buttons = await choices();
    expect(labels(buttons)).toEqual([
      'Chart: View Chart · window 1',
      'Ladder: View Chart · window 2 · in use',
    ]);
    await pick(buttons, 'Ladder: View Chart · window 2 · in use');
    expect((await raise).source.appId).toBe('ladder');
    expect(handled).toEqual(['ladder for an instrument']);
  });
});

describe('a choice', () => {
  it('is cancelled with Escape', async () => {
    const { blotter } = await resolving();
    const raise = raised(blotter);

    await choices();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    await expect(raise).rejects.toThrow('UserCancelledResolution');
  });

  it('ends when its app replaces it, and the new one shows', async () => {
    const { blotter, handled } = await resolving();
    const first = raised(blotter);
    const shown = await choices();
    const second = raised(blotter, true);

    await expect(first).rejects.toThrow('UserCancelledResolution');
    await pick(await choices(shown), 'Chart: View Chart · new window');
    expect((await second).source.appId).toBe('chart');
    expect(handled).toEqual(['new chart']);
  });

  it('is cancelled at once on a desk without the resolver', async () => {
    const started = await createDesk(desk);
    const { fdc3: blotter } = await started.connect('blotter');

    await expect(raised(blotter)).rejects.toThrow('UserCancelledResolution');
  });
});
