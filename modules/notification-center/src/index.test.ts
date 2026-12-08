// @vitest-environment happy-dom
import type { Context, ContextMetadata } from '@finos/fdc3-standard';
import {
  type ModuleContext,
  type ModuleManifest,
  type Placement,
  defineModule,
} from '@qordia/module';
import { type TestDesk, createDesk } from '@qordia/testing';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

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

/**
 * A desk with the center, where blotter is open. `handled` lists each intent an app handled,
 * `context` is the center's, `shows` what it showed its window with and `placed` where it put
 * it.
 */
async function centered() {
  const handled: { intent: string; context: Context; metadata?: ContextMetadata }[] = [];
  const shows: ({ focus?: boolean } | undefined)[] = [];
  const placed: Placement[] = [];
  let context: ModuleContext | undefined;
  const watched = defineModule({
    activate(ctx) {
      context = ctx;
      const show = (options?: { focus?: boolean }) => {
        shows.push(options);
        return ctx.window.show(options);
      };
      const setBounds: ModuleContext['window']['setBounds'] = (bounds) => {
        placed.push(bounds);
        return ctx.window.setBounds(bounds);
      };
      return center.activate({ ...ctx, window: { ...ctx.window, show, setBounds } });
    },
  });
  const started = await createDesk(desk, {
    modules: [
      { manifest: manifest as ModuleManifest, definition: watched },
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
  if (!context) throw new Error('the center has not activated');
  return { desk: started, notifications, handled, context, shows, placed };
}

/** The toasts shown, newest first, once there are `count`. */
async function toasts(count: number): Promise<HTMLElement[]> {
  let shown: HTMLElement[] = [];
  await vi.waitFor(() => {
    shown = [...document.querySelectorAll<HTMLElement>('main > .q-toast')];
    expect(shown).toHaveLength(count);
  });
  return shown;
}

function press(toast: HTMLElement | undefined, label: string): void {
  const buttons = [...(toast?.querySelectorAll('button') ?? [])];
  buttons.find((button) => button.textContent === label)?.click();
}

afterEach(() => {
  vi.unstubAllGlobals();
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

describe("the notification center's place", () => {
  // A scale of its own for each test, which tells of its changes.
  let scale: EventTarget;
  beforeEach(() => {
    scale = new EventTarget();
    vi.stubGlobal('matchMedia', () => scale);
  });
  const area = { x: 0, y: 0, width: 2560, height: 1440 };

  // The corner is 12 pixels in from the work area's: the new one, or the one it had.
  it.each([
    [
      'the monitors change',
      (desk: TestDesk) => {
        desk.setMonitors([{ name: 'wide', area, work: { ...area, height: 1392 }, dpi: 96 }]);
      },
      [2560 - 12, 1392 - 12],
    ],
    [
      'its scale changes',
      () => {
        scale.dispatchEvent(new Event('change'));
      },
      [1920 - 12, 1080 - 12],
    ],
  ])('fits its toasts again as %s, without showing its window again', async (_, change, corner) => {
    const { desk: started, notifications, shows, placed } = await centered();
    await notifications.create({ title: 'Filled' });
    await toasts(1);
    await vi.waitFor(() => {
      expect(shows.length).toBeGreaterThan(0);
    });
    const [showed, fitted] = [shows.length, placed.length];
    change(started);
    await vi.waitFor(() => {
      const { position, size } = placed.at(-1) ?? {};
      expect([
        placed.length > fitted,
        (position?.x ?? 0) + (size?.width ?? 0),
        (position?.y ?? 0) + (size?.height ?? 0),
      ]).toEqual([true, ...corner]);
    });
    expect(shows).toHaveLength(showed);
  });
});

const panel = () => document.querySelector<HTMLElement>('.q-history');

/** The titles of the history's entries, newest first. */
function entries(): (string | null)[] {
  return [...document.querySelectorAll('.q-history li h2')].map((title) => title.textContent);
}

/** Opens the history panel, as the center's dock item does, and waits for the keyboard. */
async function openHistory(context: ModuleContext): Promise<void> {
  await context.commands.execute('qordia.notification-center.history');
  await vi.waitFor(() => {
    expect(document.activeElement).toBe(panel());
  });
}

describe("the notification center's history", () => {
  it('keeps the notifications, which its command shows in place of the toasts, with the keyboard', async () => {
    const { notifications, context, shows } = await centered();
    await notifications.create({ title: 'Filled', context: instrument });
    await notifications.create({ title: 'Rejected' });
    await toasts(2);
    expect(panel()?.hidden).toBe(true);

    await openHistory(context);
    expect(entries()).toEqual(['Rejected', 'Filled']);
    expect(shows).toContainEqual({ focus: true });
    await toasts(0);
    await notifications.create({ title: 'Cancelled' });
    await vi.waitFor(() => {
      expect(entries()).toEqual(['Cancelled', 'Rejected', 'Filled']);
    });
    await toasts(0);
    // Like a flyout, it closes once the user goes to another window.
    globalThis.dispatchEvent(new Event('blur'));
    expect(panel()?.hidden).toBe(true);
  });

  it('closes with Escape, and forgets one with its close button and all with Clear all', async () => {
    const { notifications, context, placed } = await centered();
    await notifications.create({ title: 'Filled' });
    await notifications.create({ title: 'Rejected' });
    await openHistory(context);
    panel()?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(panel()?.hidden).toBe(true);

    await openHistory(context);
    const [rejected, filled] = document.querySelectorAll<HTMLElement>('.q-history li');
    rejected?.querySelector('button')?.focus();
    press(rejected, '×');
    expect(entries()).toEqual(['Filled']);
    expect(document.activeElement).toBe(filled?.querySelector('button'));
    const before = placed.length;
    press(panel()?.querySelector('header') as HTMLElement, 'Clear all');
    expect(entries()).toEqual([]);
    // The window fits what is left.
    await vi.waitFor(() => {
      expect(placed.length).toBeGreaterThan(before);
    });
    expect(panel()?.querySelector('p')?.hidden).toBe(false);
    expect(document.activeElement).toBe(panel());
  });

  it("raises a button's intent with the metadata, forgets the notification and closes", async () => {
    const { notifications, context, handled } = await centered();
    await notifications.create({ title: 'Filled', context: instrument, metadata });
    await openHistory(context);
    press(document.querySelector<HTMLElement>('.q-history li') ?? undefined, 'Chart it');
    expect(panel()?.hidden).toBe(true);
    expect(entries()).toEqual([]);
    await vi.waitFor(() => {
      expect(handled).toHaveLength(1);
    });
    expect(handled[0]?.metadata).toMatchObject(metadata);
  });
});

describe("the notification center's settings", () => {
  it('shows each toast for durationSeconds, and after that only in the history', async () => {
    const { notifications, context } = await centered();
    await context.settings.set('durationSeconds', 1);
    await notifications.create({ title: 'Filled' });
    await toasts(1);
    await vi.waitFor(
      async () => {
        await toasts(0);
      },
      { timeout: 3000 },
    );
    await openHistory(context);
    expect(entries()).toEqual(['Filled']);
  });

  it('has the system show new notifications when toasts is os, and toasts those it cannot', async () => {
    const { desk: started, notifications, context } = await centered();
    await context.settings.set('toasts', 'os');
    for (const n of [1, 2, 3, 4, 5, 6]) {
      await notifications.create({ title: `n${String(n)}`, body: 'at 189.20' });
    }
    const shown = await toasts(1);
    expect(shown[0]?.querySelector('h2')?.textContent).toBe('n6');
    expect(started.systemNotifications).toHaveLength(5);
    expect(started.systemNotifications[0]).toEqual({ title: 'Blotter: n1', body: 'at 189.20' });
    await openHistory(context);
    expect(entries()).toHaveLength(6);
  });

  it('toasts a notification the system refuses, as one too large once it has its buttons', async () => {
    const { desk: started, notifications, context } = await centered();
    await context.settings.set('toasts', 'os');
    const logged = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    // Within 64 KiB as asked for, and past it with its id, sender and contributed button.
    await notifications.create({ title: 'Big', body: 'x'.repeat(65_420), context: instrument });
    const shown = await toasts(1);
    expect(shown[0]?.querySelector('h2')?.textContent).toBe('Big');
    expect(started.systemNotifications).toEqual([]);
    const refused = 'Qordia: the notification center could not have the system show a notification';
    expect(logged).toHaveBeenCalledWith(
      refused,
      expect.objectContaining({ code: 'limit_exceeded' }),
    );
    logged.mockRestore();
  });
});
