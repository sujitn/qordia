import type { NotificationAction, ShownNotification } from '@qordia/module';
import { button, closeButton, toast } from '@qordia/ui-kit';

/** How many notifications the history keeps. */
const KEPT = 50;
const TIME = new Intl.DateTimeFormat([], { hour: '2-digit', minute: '2-digit' });

/** What a press of a notification's button does. */
export type Press = (notification: ShownNotification, action: NotificationAction) => void;

/** The card of `notification`, which says it is `from` someone, and whose close calls `onClose`. */
export function card(
  notification: ShownNotification,
  from: string,
  press: Press,
  onClose: () => void,
): HTMLElement {
  const { id, title, body } = notification;
  const actions = notification.actions.map((action) => ({
    title: action.title,
    onClick: () => {
      press(notification, action);
    },
  }));
  const made = toast({ from, title, body, actions }, onClose);
  made.dataset['id'] = id;
  return made;
}

/** What the user does in the history panel. */
export interface HistoryActions {
  readonly press: Press;
  /** Closed the panel, by its button or Escape. */
  readonly close: () => void;
  /** Closed one notification, or all of them. */
  readonly changed: () => void;
}

/** The notifications of this session, newest first, and the panel that shows them. */
export interface History {
  readonly panel: HTMLElement;
  /** Puts `notification` first, and forgets the oldest past fifty. */
  add(notification: ShownNotification): void;
  /** Forgets the notification `id`. The keyboard goes to the next one, if it was on this one. */
  remove(id: string): void;
}

export function createHistory(actions: HistoryActions): History {
  const list = document.createElement('ol');
  const empty = document.createElement('p');
  empty.className = 'q-muted';
  empty.textContent = 'No notifications';
  const heading = document.createElement('h1');
  heading.className = 'q-heading';
  heading.textContent = 'Notifications';
  const clear = button('Clear all', 'q-button', () => {
    list.replaceChildren();
    update();
    panel.focus();
    actions.changed();
  });
  const header = document.createElement('header');
  header.append(heading, clear, closeButton(actions.close));
  const panel = document.createElement('section');
  panel.className = 'q-history';
  panel.tabIndex = -1;
  panel.setAttribute('aria-label', 'Notifications');
  panel.append(header, list, empty);
  panel.addEventListener('keydown', (event) => {
    if (event.key === 'Escape') {
      actions.close();
    }
  });
  const update = (): void => {
    const none = list.childElementCount === 0;
    empty.hidden = !none;
    clear.disabled = none;
  };
  update();
  const remove = (id: string): void => {
    const item = list.querySelector(`[data-id="${CSS.escape(id)}"]`)?.parentElement;
    if (!item) {
      return;
    }
    const next = item.nextElementSibling ?? item.previousElementSibling;
    const focused = item.contains(document.activeElement);
    item.remove();
    update();
    if (focused) {
      (next?.querySelector('button') ?? panel).focus();
    }
  };
  const add = (notification: ShownNotification): void => {
    const from = `${notification.app.title}, ${TIME.format(new Date())}`;
    const item = document.createElement('li');
    item.append(
      card(notification, from, actions.press, () => {
        remove(notification.id);
        actions.changed();
      }),
    );
    list.prepend(item);
    list.children.item(KEPT)?.remove();
    update();
  };
  return { panel, add, remove };
}
