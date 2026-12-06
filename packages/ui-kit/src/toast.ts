import { button } from './button';

/** A button on a toast. */
export interface ToastAction {
  /** Its text. */
  readonly title: string;
  readonly onClick: () => void;
}

/** What a toast shows. */
export interface ToastContent {
  /** Who it is from. */
  readonly from: string;
  readonly title: string;
  readonly body?: string | undefined;
  readonly actions: readonly ToastAction[];
}

/**
 * A toast: who it is from and a close button that calls `onClose`, then its title and body, cut
 * to a few lines each, and its buttons.
 */
export function toast(content: ToastContent, onClose: () => void): HTMLElement {
  const from = document.createElement('span');
  from.className = 'q-toast-from';
  from.textContent = content.from;
  const close = button('×', 'q-toast-close', onClose);
  close.setAttribute('aria-label', 'Close');
  const header = document.createElement('header');
  header.append(from, close);
  const title = document.createElement('h2');
  title.textContent = content.title;
  const card = document.createElement('section');
  card.className = 'q-toast';
  card.append(header, title);
  if (content.body !== undefined) {
    const body = document.createElement('p');
    body.textContent = content.body;
    card.append(body);
  }
  if (content.actions.length > 0) {
    const actions = document.createElement('div');
    actions.className = 'q-actions';
    actions.append(
      ...content.actions.map(({ title, onClick }) => button(title, 'q-button', onClick)),
    );
    card.append(actions);
  }
  return card;
}
