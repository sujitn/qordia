/**
 * Qordia's dock: a bar along an edge of the primary monitor. It opens the desk's apps, shows each
 * open app window and the user channel it is on, puts windows on other channels, runs the buttons
 * the desk's modules contribute, signs the user out on a desk they sign in to, and can keep its
 * edge of the screen, so windows maximise beside it.
 *
 * @packageDocumentation
 */
import type { AppMetadata, Channel } from '@finos/fdc3-standard';
import {
  type DockItemInfo,
  type ModuleContext,
  type Monitor,
  type Placement,
  type SettingValue,
  type WindowInfo,
  defineModule,
} from '@qordia/module';
import { adoptKit, failures, onScaleChange, serially } from '@qordia/ui-kit';

import manifest from '../qordia-module.json';
import {
  CSS,
  type WindowActions,
  focusKey,
  group,
  redraw,
  signOutTile,
  tile,
  windowEntry,
} from './parts';

/** How thick the dock is, in logical pixels: as wide as its manifest opens it. */
const THICKNESS = manifest.window.width;
/** The events after which the dock lists the open windows again. */
const CHANGES = ['app.launched', 'app.closed', 'window.channelChanged'] as const;

const failed = failures('the dock');

/** The edge of the primary monitor the dock lies along. */
type Edge = 'left' | 'top' | 'bottom';

/** Where the dock lies all along `edge` of the primary monitor's work area. */
function bounds(monitors: Monitor[], edge: SettingValue): Required<Placement> | undefined {
  const [primary] = monitors;
  if (primary === undefined) {
    return undefined;
  }
  const { x, y, width, height } = primary.work;
  const size = edge === 'left' ? { width: THICKNESS, height } : { width, height: THICKNESS };
  return { position: { x, y: edge === 'bottom' ? y + height - THICKNESS : y }, size };
}

/**
 * Calls `changed` as the screen or its work area changes, where the page hears it: WebView2 does,
 * as the Window Management API has it, and WebKit does not.
 */
function onScreenChange(changed: () => void): void {
  if ('onchange' in screen) {
    (screen as unknown as EventTarget).addEventListener('change', changed);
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
 * The open app windows, each with its user channel, which the user changes if the dock `picks`.
 * Answers its element, and what to call when the windows may have changed.
 */
function openWindows(
  { windows, channels: picker }: ModuleContext,
  apps: readonly AppMetadata[],
  channels: readonly Channel[],
  picks: boolean,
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
  const toggle = (instanceId: string): void => {
    if (expanded === instanceId) {
      close(instanceId);
    } else {
      expanded = instanceId;
      draw();
    }
  };
  const actions: WindowActions = {
    focus: (instanceId) => {
      windows.focus(instanceId).catch(failed('bring a window to the front'));
    },
    toggle: picks ? toggle : undefined,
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

/**
 * The dock's bar, with only the parts the desk granted it the permissions for. Its open windows,
 * if it shows them, are listed again as they change.
 */
async function barOf(ctx: ModuleContext): Promise<HTMLElement> {
  const { module, fdc3, windows, dock, auth, events } = ctx;
  const launches = module.permissions.includes('apps.launch');
  const manages = module.permissions.includes('windows.manage');
  const signsOut = module.permissions.includes('auth.signOut');
  const [apps, channels, items, session] = await Promise.all([
    launches ? windows.apps() : [],
    manages ? fdc3.getUserChannels() : [],
    dock.items(),
    signsOut ? auth.getSession() : null,
  ]);
  const bar = document.createElement('main');
  if (launches) {
    bar.append(appTiles(ctx, apps));
  }
  if (manages) {
    const picks = module.permissions.includes('channels.manage');
    const shown = openWindows(ctx, apps, channels, picks);
    bar.append(shown.element);
    await Promise.all(CHANGES.map((type) => events.on(type, shown.refresh)));
    shown.refresh();
  }
  bar.append(itemTiles(ctx, items));
  if (session !== null) {
    bar.append(
      signOutTile(() => {
        auth.signOut().catch(failed('sign out'));
      }),
    );
  }
  return bar;
}

export default defineModule({
  async activate(ctx) {
    adoptKit(CSS);
    const { module, settings, window, commands } = ctx;
    const bar = await barOf(ctx);
    document.body.replaceChildren(bar);
    const granted = module.permissions.includes('screen.reserve');
    // Whether the desk keeps strips at all, which only Windows does.
    let keepsStrips = false;
    let showDue = false;
    // One turn at a time, so a change of screen cannot place the dock as it takes its place.
    const settle = serially(async () => {
      const shows = showDue;
      showDue = false;
      const edge = await settings.get<Edge>('position');
      bar.classList.toggle('q-dock-side', edge === 'left');
      const keeping = granted && (await settings.get<boolean>('reserve'));
      if (shows && granted) {
        // The desk puts a dock that keeps its edge there, and keeps it again as the dock shows.
        const wanted = keeping ? { edge, thickness: THICKNESS } : null;
        keepsStrips = await window.reserveEdge(wanted);
      }
      if (!(keeping && keepsStrips)) {
        await window.place((monitors) => bounds(monitors, edge));
      }
      if (shows) {
        await window.show();
      }
    }, failed('take its place'));
    const arrange = () => {
      showDue = true;
      settle();
    };
    arrange();
    // A dock that keeps no strip places itself again, shown or not, as its window moves to a
    // monitor of another scale, which sized it at the old one, or the monitors change: at once
    // where the page hears the screen change, and once the desk says they settled. The desk moves
    // one that keeps its strip.
    onScaleChange(settle);
    onScreenChange(settle);
    await window.onMonitorsChange(settle);
    await Promise.all(['position', 'reserve'].map((name) => settings.onChange(name, arrange)));
    // The way back after the user closes or minimises the dock, which has no taskbar button.
    await commands.handle(`${module.id}.show`, arrange);
  },
});
