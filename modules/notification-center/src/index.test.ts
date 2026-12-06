// @vitest-environment happy-dom
import type { Context, ContextMetadata } from '@finos/fdc3-standard';
import { type ModuleManifest, defineModule } from '@qordia/module';
import { createDesk } from '@qordia/testing';
import { afterEach, describe, expect, it, vi } from 'vitest';

import manifest from '../qordia-module.json';
import center from './index';

const handling = (appId: string, title: string, intent: string) => ({
  appId,
  title,
  type: 'web' as const,
  details: { url: `${appId}/index.html` },
  interop: { intents: { listensFor: { [intent]: { contexts: ['fdc3.instrument'] } } } },
});
const desk: Parameters<typeof createDesk>[0] = {
  platform: { id: 'test', name: 'Test' },
  apps: [
    { appId: 'blotter', title: 'Blotter', type: 'web', details: { url: 'blotter/index.html' } },
    handling('ticket', 'Ticket', 'StartTrade'),
    handling('chart', 'Chart', 'ViewChart'),
  ],
};
/** A module that adds a button to notifications about instruments. */
const charts: ModuleManifest = {
  id: 'acme.charts',
  version: '1.0.0',
  engine: '*',
  title: 'Charts',
  main: 'index.js',
  contributes: {
    notificationActions: [
      {
        id: 'acme.charts.chart',
        title: 'Chart it',
        intent: 'ViewChart',
        contexts: ['fdc3.instrument'],
      },
    ],
  },
};
const instrument = { type: 'fdc3.instrument', id: { ticker: 'AAPL' } };
const metadata = { traceId: 'order-7', custom: { desk: 'rates' } };

/** A desk with the center, where blotter is open. `handled` lists each intent an app handled. */
async function centered() {
  const handled: { intent: string; context: Context; metadata?: ContextMetadata }[] = [];
  const started = await createDesk(desk, {
    modules: [
      { manifest: manifest as ModuleManifest, definition: center },
      { manifest: charts, definition: defineModule({ activate: () => Promise.resolve() }) },
    ],
    onLaunch: async (appId, { fdc3 }) => {
      const intent = appId === 'ticket' ? 'StartTrade' : 'ViewChart';
      await fdc3.addIntentListener(intent, (context, metadata) => {
        handled.push({ intent, context, metadata });
      });
    },
  });
  const { notifications } = await started.connect('blotter');
  return { desk: started, notifications, handled };
}

/** The toasts shown, newest first, once there are `count`. */
async function toasts(count: number): Promise<HTMLElement[]> {
  let shown: HTMLElement[] = [];
  await vi.waitFor(() => {
    shown = [...document.querySelectorAll<HTMLElement>('.q-toast')];
    expect(shown).toHaveLength(count);
  });
  return shown;
}

function press(toast: HTMLElement | undefined, label: string): void {
  const buttons = [...(toast?.querySelectorAll('button') ?? [])];
  buttons.find((button) => button.textContent === label)?.click();
}

afterEach(() => {
  document.body.replaceChildren();
  Reflect.deleteProperty(globalThis, 'fdc3');
  Reflect.deleteProperty(globalThis, '__QORDIA__');
});

describe('the notification center', () => {
  it('shows who sent each notification, its text and its buttons, newest first', async () => {
    const { notifications } = await centered();
    await notifications.create({ title: 'Filled', body: '100 AAPL', context: instrument });
    await notifications.create({ title: 'Rejected' });

    const [rejected, filled] = await toasts(2);
    expect(rejected?.textContent).toBe('Blotter×Rejected');
    expect(filled?.textContent).toBe('Blotter×Filled100 AAPLChart it');
  });

  it("raises a button's intent with the notification's context and metadata", async () => {
    const { notifications, handled } = await centered();
    const ticket = { title: 'Ticket', intent: 'StartTrade' };
    await notifications.create({
      title: 'Filled',
      context: instrument,
      actions: [ticket],
      metadata,
    });

    press((await toasts(1))[0], 'Ticket');
    await toasts(0);
    await notifications.create({ title: 'Filled', context: instrument, metadata });
    press((await toasts(1))[0], 'Chart it');
    await vi.waitFor(() => {
      expect(handled.map(({ intent }) => intent)).toEqual(['StartTrade', 'ViewChart']);
    });
    for (const { context, metadata: heard } of handled) {
      expect(context).toEqual(instrument);
      expect(heard).toMatchObject({ ...metadata, source: { appId: 'qordia.notification-center' } });
    }
  });

  it('shows three at most, and closes one with its close button', async () => {
    const { notifications } = await centered();
    for (const title of ['one', 'two', 'three', 'four']) {
      await notifications.create({ title });
    }
    const shown = await toasts(3);
    expect(shown.map((toast) => toast.querySelector('h2')?.textContent)).toEqual([
      'four',
      'three',
      'two',
    ]);
    press(shown[0], '×');
    await toasts(2);
  });
});
