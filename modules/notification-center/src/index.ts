/**
 * Qordia's notification center: shows the desk's notifications in the corner of the primary
 * monitor, newest first, and their buttons raise intents.
 *
 * @packageDocumentation
 */
import type { DesktopAgent } from '@finos/fdc3-standard';
import {
  type NotificationAction,
  type ShownNotification,
  type ThisWindow,
  defineModule,
} from '@qordia/module';
import { adoptKit, toast } from '@qordia/ui-kit';

import manifest from '../qordia-module.json';

/** How many notifications show at once. */
const SHOWN = 3;
/** How long each shows, in milliseconds. */
const SHOWN_FOR = 8000;
/** The gap between the notifications and the edges of the monitor's work area. */
const MARGIN = 12;
/** The least height of a window the runtime makes, which a single short notification fills. */
const LEAST_HEIGHT = 150;

const CSS = `
main { display: flex; flex-direction: column; gap: 8px; min-height: ${String(LEAST_HEIGHT)}px; }
.q-toast { flex: 1 0 auto; }
`;

/** Gives the page the center's look, on top of the kit's. */
function adoptLook(): void {
  adoptKit();
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(CSS);
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
}

/** Raises the intent of `action` on `notification`, with its context and metadata. */
async function raise(
  fdc3: DesktopAgent,
  notification: ShownNotification,
  action: NotificationAction,
): Promise<void> {
  const context = action.context ?? notification.context ?? null;
  await fdc3.raiseIntent(action.intent, context, action.app ?? null, null, notification.metadata);
}

/**
 * Puts `window`, as high as `content` but within the work area, in the bottom right corner of
 * the primary monitor.
 */
async function place(window: ThisWindow, content: HTMLElement): Promise<void> {
  const [primary] = await window.monitors();
  if (primary === undefined) {
    return;
  }
  const { x, y, width: across, height: down } = primary.work;
  const { width } = manifest.window;
  const wanted = Math.max(LEAST_HEIGHT, Math.ceil(content.getBoundingClientRect().height));
  const height = Math.min(wanted, down - 2 * MARGIN);
  const position = { x: x + across - width - MARGIN, y: y + down - height - MARGIN };
  await window.setBounds({ position, size: { width, height } });
}

/** Logs that the center could not do `doing`, and why. */
function failed(doing: string): (error: unknown) => void {
  return (error) => {
    console.error(`Qordia: the notification center could not ${doing}`, error);
  };
}

/** Calls `changed` each time the page's scale changes, as when its window moves monitor. */
function onScale(changed: () => void): void {
  const current = () => matchMedia(`(resolution: ${String(globalThis.devicePixelRatio)}dppx)`);
  let scale = current();
  const heard = (): void => {
    scale.removeEventListener('change', heard);
    scale = current();
    scale.addEventListener('change', heard);
    changed();
  };
  scale.addEventListener('change', heard);
}

/**
 * Keeps `window` fitted to `list` and shown while it has notifications. Answers what to call
 * after each change: changes made while the window changes get one more change after it.
 */
function fitting(window: ThisWindow, list: HTMLElement): () => void {
  let turn = Promise.resolve();
  let due = false;
  let shown = false;
  const fit = async (): Promise<void> => {
    due = false;
    if (list.childElementCount === 0) {
      if (shown) {
        await window.hide();
        shown = false;
      }
      return;
    }
    await place(window, list);
    if (!shown) {
      await window.show();
      shown = true;
    }
  };
  return () => {
    if (!due) {
      due = true;
      turn = turn.then(fit).catch(failed('show its notifications'));
    }
  };
}

export default defineModule({
  async activate({ fdc3, notifications, window }) {
    adoptLook();
    const list = document.createElement('main');
    document.body.replaceChildren(list);
    const refresh = fitting(window, list);
    // A window that moves to a monitor of another scale was sized at the old one.
    onScale(refresh);
    await notifications.onCreated((notification) => {
      const close = (): void => {
        if (card.isConnected) {
          card.remove();
          refresh();
        }
      };
      const press = (action: NotificationAction) => () => {
        close();
        raise(fdc3, notification, action).catch(failed(`raise ${action.intent}`));
      };
      const { app, title, body, actions } = notification;
      const buttons = actions.map((action) => ({ title: action.title, onClick: press(action) }));
      const card = toast({ from: app.title, title, body, actions: buttons }, close);
      list.prepend(card);
      list.children.item(SHOWN)?.remove();
      setTimeout(close, SHOWN_FOR);
      refresh();
    });
  },
});
