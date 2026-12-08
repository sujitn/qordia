// @vitest-environment happy-dom
import {
  type ModuleContext,
  type ModuleInfo,
  type ModuleManifest,
  type Placement,
  type ReservedEdge,
  defineModule,
} from '@qordia/module';
import { createDesk } from '@qordia/testing';
import { afterEach, describe, expect, it, vi } from 'vitest';

import manifest from '../qordia-module.json';
import dock from './index';

const app = (appId: string, title: string) => ({
  appId,
  title,
  type: 'web' as const,
  details: { url: `${appId}/index.html` },
});
const desk: Parameters<typeof createDesk>[0] = {
  platform: { id: 'test', name: 'Test' },
  apps: [
    app('blotter', 'Blotter'),
    { ...app('chart', 'Chart'), icons: [{ src: 'chart/icon.png' }] },
  ],
};
/** A permission a desk may grant a module. */
type Permission = ModuleInfo['permissions'][number];

/** A module with a command, and a dock item that runs it. */
const audit: ModuleManifest = {
  id: 'acme.audit',
  version: '1.0.0',
  engine: '*',
  title: 'Audit',
  main: 'index.js',
  contributes: {
    commands: [{ id: 'acme.audit.show', title: 'Show the audit log' }],
    dockItems: [{ id: 'acme.audit.dock', title: 'Audit', command: 'acme.audit.show' }],
  },
};

/**
 * The dock's manifest, with the id `id` and its command's to match, asking for the permissions it
 * does but `withheld`, as a desk that does not grant those gives it.
 */
function renamed(id: string, withheld: readonly Permission[] = []): ModuleManifest {
  const own = manifest as ModuleManifest;
  const commands = [{ id: `${id}.show`, title: 'Show the dock', tray: true }];
  const permissions = (own.permissions ?? []).filter((granted) => !withheld.includes(granted));
  return { ...own, id, permissions, contributes: { ...own.contributes, commands } };
}

interface Docked {
  id?: string;
  shown?: () => void;
  withheld?: readonly Permission[];
}

/**
 * A desk with a dock of the id `id`, granted what it asks for but `withheld`, and the module
 * `audit`, which calls `shown` when run.
 */
function docked({ id = 'qordia.dock', shown = vi.fn(), withheld = [] }: Docked = {}) {
  const handled = defineModule({
    async activate({ commands }) {
      await commands.handle('acme.audit.show', shown);
    },
  });
  return createDesk(desk, {
    modules: [
      { manifest: renamed(id, withheld), definition: dock },
      { manifest: audit, definition: handled },
    ],
  });
}

/** The element `selector` finds, once there is one. */
async function found(selector: string): Promise<HTMLElement> {
  return vi.waitFor(() => {
    const element = document.querySelector<HTMLElement>(selector);
    expect(element).not.toBeNull();
    return element as HTMLElement;
  });
}

/** The swatch of the user channel of `appId`'s window. */
const channelOf = (appId: string) => found(`[data-app="${appId}"] > .q-dock-swatch`);

afterEach(() => {
  vi.restoreAllMocks();
  document.body.replaceChildren();
  document.adoptedStyleSheets = [];
  Reflect.deleteProperty(globalThis, 'fdc3');
  Reflect.deleteProperty(globalThis, '__QORDIA__');
});

describe('the dock', () => {
  it("opens the desk's apps, and shows each open window with its app's icon", async () => {
    const started = await docked();
    await started.connect('blotter');
    expect((await found('[data-app="blotter"] .q-dock-tile')).textContent).toBe('B');
    (await found('[aria-label="Apps"] [aria-label="Chart"]')).click();

    const chart = await found('[data-app="chart"] .q-dock-tile img');
    expect(chart.getAttribute('src')).toMatch(/^https:.*\/chart\/icon\.png$/);
    expect(document.querySelectorAll('.q-dock-window')).toHaveLength(2);
  });
});

describe("the dock's channel picker", () => {
  it('puts a window on the channel the user picks, and shows the one its app joins', async () => {
    const started = await docked();
    const { fdc3: blotter } = await started.connect('blotter');
    const [one, two] = await blotter.getUserChannels();
    (await channelOf('blotter')).click();
    (await found(`[data-channel="${String(one?.id)}"]`)).click();

    await vi.waitFor(async () => {
      expect((await blotter.getCurrentChannel())?.id).toBe(one?.id);
      const label = (await channelOf('blotter')).getAttribute('aria-label');
      expect(label).toBe(`Blotter: ${String(one?.displayMetadata?.name)}. Change channel`);
    });
    expect(document.querySelector('[data-channel]')).toBeNull();
    await blotter.joinUserChannel(String(two?.id));
    await vi.waitFor(async () => {
      expect((await channelOf('blotter')).getAttribute('aria-label')).toContain(
        String(two?.displayMetadata?.name),
      );
    });
  });

  it("hides the channels on Escape, and leaves the keyboard on the window's swatch", async () => {
    const started = await docked();
    await started.connect('blotter');
    const swatch = await channelOf('blotter');
    swatch.focus();
    swatch.click();
    const none = await found('[data-channel=""]');
    expect(none.getAttribute('aria-pressed')).toBe('true');
    expect(document.activeElement?.getAttribute('aria-expanded')).toBe('true');

    none.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(document.querySelector('[data-channel]')).toBeNull();
    expect(document.activeElement?.getAttribute('aria-expanded')).toBe('false');
  });
});

describe("the dock's windows and place", () => {
  it('tells windows of the same app apart', async () => {
    const started = await docked();
    await started.connect('blotter');
    await started.connect('blotter');
    await vi.waitFor(() => {
      const tiles = [...document.querySelectorAll('.q-dock-window .q-dock-tile')];
      expect(tiles.map((tile) => tile.getAttribute('aria-label'))).toEqual([
        'Blotter, window 1',
        'Blotter, window 2',
      ]);
    });
  });

  it('lies along the edge its position setting names', async () => {
    const placed: Placement[] = [];
    let context: ModuleContext | undefined;
    const watched = defineModule({
      activate(ctx) {
        context = ctx;
        const setBounds = (bounds: Placement) => {
          placed.push(bounds);
          return ctx.window.setBounds(bounds);
        };
        return dock.activate({ ...ctx, window: { ...ctx.window, setBounds } });
      },
    });
    await createDesk(desk, {
      modules: [{ manifest: manifest as ModuleManifest, definition: watched }],
    });
    if (!context) throw new Error('the dock has not activated');
    const [primary] = await context.window.monitors();
    const { x, y, width, height } = primary?.work ?? { x: 0, y: 0, width: 0, height: 0 };
    const side = () => document.querySelector('main')?.classList.contains('q-dock-side');
    const last = (bounds: Placement) =>
      vi.waitFor(() => {
        expect(placed.at(-1)).toEqual(bounds);
      });

    await last({ position: { x, y }, size: { width: 52, height } });
    expect(side()).toBe(true);
    await context.settings.set('position', 'bottom');
    await last({ position: { x, y: y + height - 52 }, size: { width, height: 52 } });
    expect(side()).toBe(false);
    await context.settings.set('position', 'top');
    await last({ position: { x, y }, size: { width, height: 52 } });
    placed.length = 0;
    await context.commands.execute('qordia.dock.show');
    await last({ position: { x, y }, size: { width, height: 52 } });
  });
});

/**
 * A desk with the dock, whose window notes the strips the dock asks to keep and where it places
 * itself. The desk keeps strips while `keeps.now` says so.
 */
async function watchedEdge(keeps: { now: boolean }) {
  const reserved: (ReservedEdge | null)[] = [];
  const placed: Placement[] = [];
  let context: ModuleContext | undefined;
  const watched = defineModule({
    activate(ctx) {
      context = ctx;
      const window = {
        ...ctx.window,
        setBounds: (bounds: Placement) => {
          placed.push(bounds);
          return ctx.window.setBounds(bounds);
        },
        reserveEdge: async (edge: ReservedEdge | null) => {
          reserved.push(edge);
          await ctx.window.reserveEdge(edge);
          return keeps.now;
        },
      };
      return dock.activate({ ...ctx, window });
    },
  });
  await createDesk(desk, {
    modules: [{ manifest: manifest as ModuleManifest, definition: watched }],
  });
  if (!context) throw new Error('the dock has not activated');
  return { reserved, placed, settings: context.settings };
}

describe("the dock's edge", () => {
  it('keeps its edge once its reserve setting is on, and places itself where the desk keeps none', async () => {
    const keeps = { now: true };
    const { reserved, placed, settings } = await watchedEdge(keeps);
    // Off by default, it gives back any strip it kept, and places itself.
    await vi.waitFor(() => {
      expect([reserved, placed.length > 0]).toEqual([[null], true]);
    });
    placed.length = 0;
    await settings.set('reserve', true);
    await vi.waitFor(() => {
      expect(reserved.at(-1)).toEqual({ edge: 'left', thickness: 52 });
    });
    expect(placed).toEqual([]);
    // Off Windows the desk keeps no edge, so the dock places itself.
    keeps.now = false;
    await settings.set('position', 'top');
    await vi.waitFor(() => {
      expect(reserved.at(-1)).toEqual({ edge: 'top', thickness: 52 });
      expect(placed.at(-1)?.size?.height).toBe(52);
    });
  });

  it('keeps no edge when the desk does not grant it screen.reserve', async () => {
    const reserveEdge = vi.fn();
    const watched = defineModule({
      activate: (ctx) => dock.activate({ ...ctx, window: { ...ctx.window, reserveEdge } }),
    });
    await createDesk(desk, {
      modules: [{ manifest: renamed('qordia.dock', ['screen.reserve']), definition: watched }],
    });
    await vi.waitFor(() => {
      expect(document.querySelector('[aria-label="Apps"]')).not.toBeNull();
    });
    expect(reserveEdge).not.toHaveBeenCalled();
  });
});

describe("the dock's sign-out", () => {
  const signedIn = { ...desk, auth: { issuer: 'https://login.acme.example', clientId: 'q' } };

  it('signs the user out once they confirm, and Escape or leaving takes the offer back', async () => {
    const deactivate = vi.fn();
    const definition = { ...dock, deactivate };
    await createDesk(signedIn, { modules: [{ manifest: manifest as ModuleManifest, definition }] });
    const offer = await found('[aria-label="Sign out…"]');
    offer.focus();
    offer.click();
    const confirm = await found('.q-dock-confirm');
    expect(offer.getAttribute('aria-expanded')).toBe('true');
    // A held Enter that showed the button goes on to the tile, not to the button.
    expect(document.activeElement).toBe(offer);

    offer.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(document.querySelector('.q-dock-confirm')).toBeNull();
    for (const leave of [
      () => document.body.dispatchEvent(new Event('pointerdown', { bubbles: true })),
      () => window.dispatchEvent(new Event('blur')),
    ]) {
      offer.click();
      await found('.q-dock-confirm');
      leave();
      expect(document.querySelector('.q-dock-confirm')).toBeNull();
    }
    expect(confirm.isConnected).toBe(false);
    expect(deactivate).not.toHaveBeenCalled();
    offer.click();
    (await found('.q-dock-confirm')).click();
    await vi.waitFor(() => {
      expect(deactivate).toHaveBeenCalledOnce();
    });
  });

  it('offers none on a desk nobody signs in to', async () => {
    await docked();
    await found('[aria-label="Apps"]');
    expect(document.querySelector('[aria-label="Sign out…"]')).toBeNull();
  });

  it('offers none when the dock is not granted auth.signOut', async () => {
    const capped = renamed('qordia.dock', ['auth.signOut']);
    await createDesk(signedIn, { modules: [{ manifest: capped, definition: dock }] });
    await found('[aria-label="Apps"]');
    expect(document.querySelector('[aria-label="Sign out…"]')).toBeNull();
  });
});

describe('the dock, as any module', () => {
  it("runs the buttons the desk's modules contribute", async () => {
    const shown = vi.fn();
    await docked({ shown });
    (await found('[aria-label="Tools"] [aria-label="Audit"]')).click();
    await vi.waitFor(() => {
      expect(shown).toHaveBeenCalledOnce();
    });
  });

  it('works the same from any package, as nothing in the desk names it', async () => {
    const started = await docked({ id: 'acme.dock' });
    const { fdc3: blotter } = await started.connect('blotter');
    (await channelOf('blotter')).click();
    (await found('[data-channel="fdc3.channel.3"]')).click();
    await vi.waitFor(async () => {
      expect((await blotter.getCurrentChannel())?.id).toBe('fdc3.channel.3');
    });
  });
});

describe('the dock, as the desk grants it', () => {
  it('opens no apps when the desk does not grant apps.launch', async () => {
    const started = await docked({ withheld: ['apps.launch'] });
    await started.connect('blotter');
    await found('[data-app="blotter"]');
    await found('[aria-label="Tools"] [aria-label="Audit"]');
    expect(document.querySelector('[aria-label="Apps"]')).toBeNull();
  });

  it('shows no windows when the desk does not grant windows.manage', async () => {
    const logged = vi.spyOn(console, 'error');
    const started = await docked({ withheld: ['windows.manage'] });
    await started.connect('blotter');
    await found('[aria-label="Tools"] [aria-label="Audit"]');
    await found('[aria-label="Apps"] [aria-label="Chart"]');
    expect(document.querySelector('[aria-label="Open windows"]')).toBeNull();
    expect(logged).not.toHaveBeenCalled();
  });

  it("shows a window's channel but offers no other when the desk does not grant channels.manage", async () => {
    const started = await docked({ withheld: ['channels.manage'] });
    const { fdc3: blotter } = await started.connect('blotter');
    const [one] = await blotter.getUserChannels();
    await blotter.joinUserChannel(String(one?.id));
    const name = String(one?.displayMetadata?.name);
    await vi.waitFor(async () => {
      expect((await channelOf('blotter')).getAttribute('aria-label')).toBe(`Blotter: ${name}`);
    });
    const swatch = await channelOf('blotter');
    expect(swatch.matches('button')).toBe(false);
    swatch.click();
    expect(document.querySelector('[data-channel]')).toBeNull();
  });
});
