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
import { adoptKit, onScaleChange, serially, toast } from '@qordia/ui-kit';

import manifest from '../qordia-module.json';

/** How many notifications show at once. */
const SHOWN = 3;
/** How long each shows, in milliseconds. */
const SHOWN_FOR = 8000;
/** The gap between the notifications and the edges of the monitor's work area. */
const MARGIN = 12;
/** The smallest window a module may ask for. */
const LEAST = 32;

const CSS = 'main { display: flex; flex-direction: column; gap: 8px; }';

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
  const wanted = Math.ceil(content.getBoundingClientRect().height);
  const height = Math.max(LEAST, Math.min(wanted, down - 2 * MARGIN));
  const position = { x: x + across - width - MARGIN, y: y + down - height - MARGIN };
  await window.setBounds({ position, size: { width, height } });
}

/** Logs that the center could not do `doing`, and why. */
function failed(doing: string): (error: unknown) => void {
  return (error) => {
    console.error(`Qordia: the notification center could not ${doing}`, error);
  };
}

/**
 * Keeps `window` fitted to `list` and shown while it has notifications. Answers what to call
 * after each change: changes made while the window changes get one more change after it.
 */
function fitting(window: ThisWindow, list: HTMLElement): () => void {
  let shown = false;
  return serially(async () => {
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
  }, failed('show its notifications'));
}

export default defineModule({
  async activate({ fdc3, notifications, window }) {
    adoptKit(CSS);
    const list = document.createElement('main');
    document.body.replaceChildren(list);
    const refresh = fitting(window, list);
    // A window that moves to a monitor of another scale was sized at the old one.
    onScaleChange(refresh);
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
