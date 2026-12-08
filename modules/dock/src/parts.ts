import type { Channel, Icon } from '@finos/fdc3-standard';
import type { WindowInfo } from '@qordia/module';
import { button } from '@qordia/ui-kit';

export const CSS = `
main {
  display: flex;
  align-items: center;
  gap: 4px;
  box-sizing: border-box;
  width: 100vw;
  height: 100vh;
  padding: 6px;
  overflow: auto;
  scrollbar-width: thin;
}
main.q-dock-side { flex-direction: column; }
.q-dock-group { display: flex; flex-direction: inherit; align-items: center; gap: 4px; }
.q-dock-group:empty { display: none; }
.q-dock-windows { flex: 1 0 auto; }
.q-dock-group + .q-dock-group {
  padding-inline-start: 4px;
  border-inline-start: 1px solid var(--q-border, GrayText);
}
main.q-dock-side .q-dock-group + .q-dock-group {
  padding: 4px 0 0;
  border: 0;
  border-top: 1px solid var(--q-border, GrayText);
}
.q-dock-window { display: flex; flex-direction: inherit; align-items: center; gap: 2px; }
.q-dock-channels { gap: 2px; }
.q-dock-tile {
  display: grid;
  flex: none;
  place-items: center;
  width: 36px;
  height: 36px;
  padding: 0;
  font-weight: 600;
}
.q-dock-tile img { width: 24px; height: 24px; }
.q-dock-tile svg { width: 20px; height: 20px; }
/* The Sign out button opens on the dock's inner side, so the tile stays under the pointer. */
.q-dock-session { flex-direction: row-reverse; }
main.q-dock-side .q-dock-session { flex-direction: column-reverse; }
.q-dock-confirm {
  font-size: 10px;
  line-height: 1.1;
  box-shadow: inset 0 0 0 1px var(--q-border, GrayText);
}
.q-dock-swatch {
  flex: none;
  width: 14px;
  height: 14px;
  padding: 0;
  border: 2px solid var(--q-border, GrayText);
  box-sizing: border-box;
  border-radius: 50%;
  background: var(--q-swatch, transparent);
}
button.q-dock-swatch { cursor: pointer; }
.q-dock-swatch[aria-pressed='true'] { outline: 2px solid currentColor; outline-offset: 1px; }
.q-dock-swatch:focus-visible { outline: 2px solid var(--q-accent, Highlight); outline-offset: 1px; }
`;

/** What the dock does when the user presses a window's parts. */
export interface WindowActions {
  /** Brings the window to the front. */
  focus: (instanceId: string) => void;
  /**
   * Shows the user channels to put the window on, or hides them; `undefined` when the dock may
   * not put windows on channels.
   */
  toggle: ((instanceId: string) => void) | undefined;
  /** Puts the window on the user channel `channelId`, or on none. */
  join: (instanceId: string, channelId: string | null) => void;
}

/** A button of class `className`, named `label` for people and screen readers. */
function labelled(className: string, label: string, onClick: () => void): HTMLButtonElement {
  const made = button('', className, onClick);
  made.title = label;
  made.setAttribute('aria-label', label);
  return made;
}

/**
 * A square button named `title` that shows the first of `icons`, or the title's first letter
 * when there is none or it does not load.
 */
export function tile(
  title: string,
  icons: readonly Icon[] | undefined,
  onClick: () => void,
): HTMLButtonElement {
  const made = labelled('q-flat q-dock-tile', title, onClick);
  const letter = Array.from(title)[0]?.toUpperCase() ?? '';
  const src = icons?.[0]?.src;
  if (src === undefined) {
    made.textContent = letter;
  } else {
    const image = document.createElement('img');
    image.alt = '';
    image.addEventListener('error', () => {
      made.textContent = letter;
    });
    image.src = src;
    made.append(image);
  }
  return made;
}

/** A group of the dock's buttons, named `label` for screen readers. */
export function group(label: string, className = ''): HTMLElement {
  const made = document.createElement('div');
  made.className = `q-dock-group ${className}`.trim();
  made.setAttribute('role', 'group');
  made.setAttribute('aria-label', label);
  return made;
}

/**
 * An open app window, named `title`: a tile that brings it to the front, and a swatch of its
 * user channel, which shows the channels to put it on if the dock may.
 * When `expanded`, those follow, as swatches with `data-channel` set. Each button's `data-key`
 * finds it again after the dock redraws.
 */
export function windowEntry(
  window: WindowInfo,
  title: string,
  icons: readonly Icon[] | undefined,
  channels: readonly Channel[],
  expanded: boolean,
  actions: WindowActions,
): HTMLElement {
  const { instanceId } = window;
  const current = channels.find((channel) => channel.id === window.channel);
  const front = tile(title, icons, () => {
    actions.focus(instanceId);
  });
  front.dataset['key'] = `${instanceId} window`;
  const on = `${title}: ${current ? nameOf(current) : 'no channel'}`;
  const { toggle } = actions;
  let picker: HTMLElement;
  if (toggle === undefined) {
    picker = swatch(current, on);
  } else {
    picker = swatch(current, `${on}. Change channel`, () => {
      toggle(instanceId);
    });
    picker.setAttribute('aria-expanded', String(expanded));
  }
  picker.dataset['key'] = `${instanceId} channel`;
  const entry = document.createElement('div');
  entry.className = 'q-dock-window';
  entry.dataset['app'] = window.appId;
  entry.append(front, picker);
  if (expanded) {
    entry.append(choices(instanceId, channels, window.channel, actions));
  }
  return entry;
}

/** The swatches of no channel and of each of `channels`, `current` pressed. */
function choices(
  instanceId: string,
  channels: readonly Channel[],
  current: string | null,
  { join }: WindowActions,
): HTMLElement {
  const row = group('User channels', 'q-dock-channels');
  for (const channel of [undefined, ...channels]) {
    const id = channel?.id ?? null;
    const made = swatch(channel, channel ? nameOf(channel) : 'No channel', () => {
      join(instanceId, id);
    });
    made.dataset['key'] = `${instanceId} ${String(id)}`;
    made.dataset['channel'] = id ?? '';
    made.setAttribute('aria-pressed', String(id === current));
    row.append(made);
  }
  return row;
}

/**
 * A round button named `label`, in the colour of `channel`, or hollow for none, or without
 * `onClick` a round picture.
 */
function swatch(channel: Channel | undefined, label: string, onClick?: () => void): HTMLElement {
  const made = onClick === undefined ? picture(label) : labelled('q-dock-swatch', label, onClick);
  const color = channel?.displayMetadata?.color;
  if (color !== undefined) {
    made.style.setProperty('--q-swatch', color);
  }
  return made;
}

/** A picture of class `q-dock-swatch`, named `label` for people and screen readers. */
function picture(label: string): HTMLElement {
  const made = document.createElement('span');
  made.className = 'q-dock-swatch';
  made.title = label;
  made.setAttribute('role', 'img');
  made.setAttribute('aria-label', label);
  return made;
}

/** The channel's name for people. */
function nameOf(channel: Channel): string {
  return channel.displayMetadata?.name ?? channel.id;
}

/**
 * A tile that offers to sign the user out: it shows a Sign out button, which calls `signOut`.
 * Pressing the tile again, Escape, a press or the keyboard going elsewhere in the dock, or going
 * to another window hides the button. It leaves the keyboard on the tile, so a held key that
 * shows the button does not press it.
 */
export function signOutTile(signOut: () => void): HTMLElement {
  const part = group('Session', 'q-dock-session');
  const confirm = button('Sign out', 'q-flat q-dock-tile q-dock-confirm', signOut);
  const expand = (expanded: boolean): void => {
    if (expanded) {
      part.append(confirm);
    } else {
      confirm.remove();
    }
    offer.setAttribute('aria-expanded', String(expanded));
  };
  // By what happens elsewhere, not by focus leaving the tile: WebKit does not focus a pressed
  // button, so the button would go before the press reached it.
  const elsewhere = (event: Event): void => {
    if (confirm.isConnected && !(event.target instanceof Node && part.contains(event.target))) {
      expand(false);
    }
  };
  const offer = labelled('q-flat q-dock-tile', 'Sign out…', () => {
    expand(!confirm.isConnected);
  });
  offer.append(powerIcon());
  offer.setAttribute('aria-expanded', 'false');
  part.addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && confirm.isConnected) {
      expand(false);
      offer.focus();
    }
  });
  document.addEventListener('pointerdown', elsewhere);
  document.addEventListener('focusin', elsewhere);
  window.addEventListener('blur', elsewhere);
  part.append(offer);
  return part;
}

/** A power symbol in the text's colour. */
function powerIcon(): SVGSVGElement {
  const SVG = 'http://www.w3.org/2000/svg';
  const icon = document.createElementNS(SVG, 'svg');
  const look = {
    viewBox: '0 0 24 24',
    fill: 'none',
    stroke: 'currentColor',
    'stroke-width': '2',
    'stroke-linecap': 'round',
    'aria-hidden': 'true',
  };
  for (const [name, value] of Object.entries(look)) {
    icon.setAttribute(name, value);
  }
  const path = document.createElementNS(SVG, 'path');
  path.setAttribute('d', 'M12 3v9M6.3 6.3a8 8 0 1 0 11.4 0');
  icon.append(path);
  return icon;
}

/**
 * Replaces the children of `parent` with `children`, and gives the keyboard back to the new
 * element with the `data-key` of the one that had it.
 */
export function redraw(parent: HTMLElement, children: readonly HTMLElement[]): void {
  const had = document.activeElement;
  const key = had instanceof HTMLElement && parent.contains(had) ? had.dataset['key'] : undefined;
  parent.replaceChildren(...children);
  if (key !== undefined) {
    focusKey(parent, key);
  }
}

/** Gives the keyboard to the element in `parent` with the `data-key` `key`, if there is one. */
export function focusKey(parent: HTMLElement, key: string): void {
  const all = parent.querySelectorAll<HTMLElement>('[data-key]');
  [...all].find((element) => element.dataset['key'] === key)?.focus();
}
