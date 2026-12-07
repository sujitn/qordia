/**
 * Qordia's dock: a bar along an edge of the primary monitor. It opens the desk's apps, shows each
 * open app window and the user channel it is on, puts windows on other channels, and runs the
 * buttons the desk's modules contribute.
 *
 * @packageDocumentation
 */
import type { AppMetadata, Channel } from '@finos/fdc3-standard';
import {
  type DockItemInfo,
  type ModuleContext,
  type Placement,
  type SettingValue,
  type ThisWindow,
  type WindowInfo,
  defineModule,
} from '@qordia/module';
import { adoptKit, onScaleChange, serially } from '@qordia/ui-kit';

import manifest from '../qordia-module.json';
import { CSS, type WindowActions, focusKey, group, redraw, tile, windowEntry } from './parts';

/** How thick the dock is, in logical pixels: as wide as its manifest opens it. */
const THICKNESS = manifest.window.width;
/** The events after which the dock lists the open windows again. */
const CHANGES = ['app.launched', 'app.closed', 'window.channelChanged'] as const;

/** Logs that the dock could not do `doing`, and why. */
function failed(doing: string): (error: unknown) => void {
  return (error) => {
    console.error(`Qordia: the dock could not ${doing}`, error);
  };
}

/** Where `window` lies all along `edge` of the primary monitor's work area, in its pixels now. */
async function bounds(
  window: ThisWindow,
  edge: SettingValue,
): Promise<Required<Placement> | undefined> {
  const [primary] = await window.monitors();
  if (primary === undefined) {
    return undefined;
  }
  const { x, y, width, height } = primary.work;
  const size = edge === 'left' ? { width: THICKNESS, height } : { width, height: THICKNESS };
  return { position: { x, y: edge === 'bottom' ? y + height - THICKNESS : y }, size };
}

/**
 * Puts `window` all along `edge` of the primary monitor's work area: `left`, `top` or `bottom`.
 * It moves there first, which may change its scale, and so the pixels the monitors are in.
 */
async function place(window: ThisWindow, edge: SettingValue): Promise<void> {
  const moving = await bounds(window, edge);
  if (moving === undefined) {
    return;
  }
  await window.setBounds({ position: moving.position });
  const there = await bounds(window, edge);
  if (there !== undefined) {
    await window.setBounds(there);
  }
}

/**
 * The name of `window` for people: its app's title, and when `all` has more windows of the app,
 * its place among them, counting those up to it in `before`.
 */
function nameOf(window: WindowInfo, before: readonly WindowInfo[], all: readonly WindowInfo[]) {
  const ofApp = (w: WindowInfo) => w.appId === window.appId;
  if (all.filter(ofApp).length < 2) {
    return window.title;
  }
  return `${window.title}, window ${String(before.filter(ofApp).length)}`;
}

/** A tile for each of the desk's apps, which opens a window of it. */
function appTiles({ windows }: ModuleContext, apps: readonly AppMetadata[]): HTMLElement {
  const tiles = group('Apps');
  for (const { appId, title, icons } of apps) {
    const open = (): void => {
      windows.open(appId).catch(failed(`open ${appId}`));
    };
    tiles.append(tile(title ?? appId, icons, open));
  }
  return tiles;
}

/** A tile for each dock item of the desk's modules, which runs its command. */
function itemTiles({ commands }: ModuleContext, items: readonly DockItemInfo[]): HTMLElement {
  const tiles = group('Tools');
  for (const { title, icon, command } of items) {
    const run = (): void => {
      commands.execute(command).catch(failed(`run ${command}`));
    };
    tiles.append(tile(title, icon === undefined ? undefined : [{ src: icon }], run));
  }
  return tiles;
}

/**
 * The open app windows, each with its user channel. Answers its element, and what to call when
 * the windows may have changed.
 */
function openWindows(
  { windows, channels: picker }: ModuleContext,
  apps: readonly AppMetadata[],
  channels: readonly Channel[],
): { element: HTMLElement; refresh: () => void } {
  const element = group('Open windows', 'q-dock-windows');
  let shown: WindowInfo[] = [];
  let expanded: string | null = null;
  const draw = (): void => {
    const icons = (appId: string) => apps.find((app) => app.appId === appId)?.icons;
    const entry = (w: WindowInfo, at: number) => {
      const name = nameOf(w, shown.slice(0, at + 1), shown);
      return windowEntry(w, name, icons(w.appId), channels, w.instanceId === expanded, actions);
    };
    redraw(element, shown.map(entry));
  };
  const close = (instanceId: string): void => {
    expanded = null;
    draw();
    focusKey(element, `${instanceId} channel`);
  };
  const actions: WindowActions = {
    focus: (instanceId) => {
      windows.focus(instanceId).catch(failed('bring a window to the front'));
    },
    toggle: (instanceId) => {
      if (expanded === instanceId) {
        close(instanceId);
      } else {
        expanded = instanceId;
        draw();
      }
    },
    join: (instanceId, channelId) => {
      close(instanceId);
      picker.join(instanceId, channelId).catch(failed('put a window on a channel'));
    },
  };
  element.addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && expanded !== null) {
      close(expanded);
    }
  });
  const refresh = serially(async () => {
    shown = await windows.list();
    expanded = shown.some((w) => w.instanceId === expanded) ? expanded : null;
    draw();
  }, failed('list the open windows'));
  return { element, refresh };
}

export default defineModule({
  async activate(ctx) {
    adoptKit(CSS);
    const { module, fdc3, windows, dock, settings, events, window, commands } = ctx;
    const [apps, channels, items] = await Promise.all([
      windows.apps(),
      fdc3.getUserChannels(),
      dock.items(),
    ]);
    const shown = openWindows(ctx, apps, channels);
    const bar = document.createElement('main');
    bar.append(appTiles(ctx, apps), shown.element, itemTiles(ctx, items));
    document.body.replaceChildren(bar);
    const arrange = serially(async () => {
      const edge = await settings.get('position');
      bar.classList.toggle('q-dock-side', edge === 'left');
      await place(window, edge);
      await window.show();
    }, failed('take its place'));
    arrange();
    // A window that moves to a monitor of another scale was sized at the old one.
    onScaleChange(arrange);
    await settings.onChange('position', arrange);
    // The way back after the user closes or minimises the dock, which has no taskbar button.
    await commands.handle(`${module.id}.show`, arrange);
    await Promise.all(CHANGES.map((type) => events.on(type, shown.refresh)));
    shown.refresh();
  },
});
