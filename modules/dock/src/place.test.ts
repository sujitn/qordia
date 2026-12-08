// @vitest-environment happy-dom
import {
  type ModuleContext,
  type ModuleManifest,
  type Placement,
  type ReservedEdge,
  defineModule,
} from '@qordia/module';
import { createDesk } from '@qordia/testing';
import { afterEach, describe, expect, it, vi } from 'vitest';

import manifest from '../qordia-module.json';
import { cleanUp, desk, renamed } from './desk.fixture';
import dock from './index';

afterEach(cleanUp);

/**
 * A desk with the dock, whose window notes the strips the dock asks to keep, where it places
 * itself and each time it shows. The desk keeps strips while `keeps.now` says so.
 */
async function watchedEdge(keeps: { now: boolean }) {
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
  await createDesk(desk, {
    modules: [{ manifest: manifest as ModuleManifest, definition: watched }],
  });
  if (!context) throw new Error('the dock has not activated');
  return { reserved, placed, shows, context };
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

describe("the dock's edge as the screen changes", () => {
  it('places itself again, without showing, where the page hears it, unless it keeps its edge', async () => {
    const changeable = screen as unknown as EventTarget;
    Object.defineProperty(changeable, 'onchange', { value: null, configurable: true });
    const changed = () => changeable.dispatchEvent(new Event('change'));
    try {
      const { reserved, placed, shows, context } = await watchedEdge({ now: true });
      const { settings } = context;
      await vi.waitFor(() => {
        expect(shows).toHaveLength(1);
      });
      placed.length = 0;
      changed();
      await vi.waitFor(() => {
        expect(placed.at(-1)?.size?.width).toBe(52);
      });
      expect(shows).toHaveLength(1);
      await settings.set('reserve', true);
      await vi.waitFor(() => {
        expect([reserved.at(-1), shows.length]).toEqual([{ edge: 'left', thickness: 52 }, 2]);
      });
      const asked = reserved.length;
      placed.length = 0;
      changed();
      await new Promise((done) => setTimeout(done, 50));
      expect([reserved.length, placed]).toEqual([asked, []]);
    } finally {
      Reflect.deleteProperty(changeable, 'onchange');
    }
  });
});
