// @vitest-environment happy-dom
import {
  type ModuleContext,
  type ModuleManifest,
  type Placement,
  type ReservedEdge,
  defineModule,
} from '@qordia/module';
import { type TestDesk, createDesk } from '@qordia/testing';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import manifest from '../qordia-module.json';
import { cleanUp, desk, renamed } from './desk.fixture';
import dock from './index';

afterEach(cleanUp);

/**
 * A desk with the dock, whose window notes the strips the dock asks to keep, where it places
 * itself and each time it shows. The desk keeps strips while `keeps.now` says so, and calls
 * `onReserve` as the dock asks it to keep one or give it back. The dock's manifest is `from`.
 */
async function watchedEdge(
  keeps: { now: boolean },
  { from = manifest, onReserve }: { from?: typeof manifest; onReserve?: () => void } = {},
) {
  const reserved: (ReservedEdge | null)[] = [];
  const placed: Placement[] = [];
  const shows: unknown[] = [];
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
          onReserve?.();
          await ctx.window.reserveEdge(edge);
          return keeps.now;
        },
        show: (options?: { focus?: boolean }) => {
          shows.push(options);
          return ctx.window.show(options);
        },
      };
      return dock.activate({ ...ctx, window });
    },
  });
  const started = await createDesk(desk, {
    modules: [{ manifest: from as ModuleManifest, definition: watched }],
  });
  if (!context) throw new Error('the dock has not activated');
  return { reserved, placed, shows, context, desk: started };
}

/**
 * Shows the dock with its command, and waits until it has, so all it was doing before has
 * finished, as it does one thing at a time.
 */
async function shownAgain(context: ModuleContext, shows: unknown[]): Promise<void> {
  const before = shows.length;
  await context.commands.execute('qordia.dock.show');
  await vi.waitFor(() => {
    expect(shows.length).toBeGreaterThan(before);
  });
}

describe("the dock's place", () => {
  it('lies along the edge its position setting names', async () => {
    const { placed, context } = await watchedEdge({ now: true });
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

describe("the dock's edge", () => {
  it('keeps its edge once its reserve setting is on, and places itself where the desk keeps none', async () => {
    const keeps = { now: true };
    const { reserved, placed, context } = await watchedEdge(keeps);
    const { settings } = context;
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

describe("the dock's edge as the screen or the monitors change", () => {
  // A screen of its own for each test, which tells of its changes, as in WebView2.
  let changeable: EventTarget;
  const changed = () => changeable.dispatchEvent(new Event('change'));
  beforeEach(() => {
    changeable = Object.assign(new EventTarget(), { onchange: null });
    vi.stubGlobal('screen', changeable);
  });

  /** One monitor at 96 dpi, with another app bar `bar` pixels deep along its left. */
  const beside = (bar: number) => {
    const area = { x: 0, y: 0, width: 2560, height: 1440 };
    return [{ name: 'wide', area, work: { ...area, x: bar, width: 2560 - bar }, dpi: 96 }];
  };

  // At once where the page hears the screen change, and on every system once the desk says the
  // monitors settled, there beside a bar 60 pixels deep, then 90.
  it.each([
    ['where the page hears it', () => changed(), 0],
    [
      'as the desk says',
      (desk: TestDesk, bar: number) => {
        desk.setMonitors(beside(bar));
      },
      60,
    ],
  ])('places itself again, without showing, %s, unless it keeps its edge', async (_, change, x) => {
    const { reserved, placed, shows, context, desk: started } = await watchedEdge({ now: true });
    await vi.waitFor(() => {
      expect(shows).toHaveLength(1);
    });
    placed.length = 0;
    change(started, 60);
    await vi.waitFor(() => {
      expect(placed.at(-1)).toMatchObject({ position: { x, y: 0 }, size: { width: 52 } });
    });
    expect(shows).toHaveLength(1);
    await context.settings.set('reserve', true);
    await vi.waitFor(() => {
      expect([reserved.at(-1), shows.length]).toEqual([{ edge: 'left', thickness: 52 }, 2]);
    });
    const asked = reserved.length;
    placed.length = 0;
    change(started, 90);
    await shownAgain(context, shows);
    // Showing it again asks for the strip again, and places it nowhere either.
    expect([reserved.length, placed]).toEqual([asked + 1, []]);
  });

  it('does not place itself beside the strip it keeps as the strip changes the screen', async () => {
    const keeping = structuredClone(manifest);
    keeping.contributes.settings.reserve.default = true;
    const { reserved, placed, shows, context } = await watchedEdge(
      { now: true },
      { from: keeping, onReserve: changed },
    );
    await vi.waitFor(() => {
      expect(shows).toHaveLength(1);
    });
    await shownAgain(context, shows);
    const strip = { edge: 'left', thickness: 52 };
    expect([reserved, placed]).toEqual([[strip, strip], []]);
  });
});
