/** One item of a pick list. */
export interface PickItem {
  /** What the item is. */
  title: string;
  /** More about it, on a line of its own. */
  detail?: string;
}

/** The keys that move between the items of a pick list, and where each moves to. */
const MOVES: Record<string, (at: number, last: number) => number> = {
  ArrowDown: (at, last) => (at < last ? at + 1 : 0),
  ArrowUp: (at, last) => (at > 0 ? at - 1 : last),
  Home: () => 0,
  End: (_, last) => last,
};

/**
 * A list of `items` the user picks one of, named `label` for screen readers. Each item is a
 * button; the arrow keys, Home and End move between them. Picking one calls `onPick` with its
 * index.
 */
export function pickList(
  items: readonly PickItem[],
  label: string,
  onPick: (index: number) => void,
): HTMLUListElement {
  const buttons = items.map((item, index) => {
    const title = document.createElement('span');
    title.className = 'q-pick-title';
    title.textContent = item.title;
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'q-flat';
    button.append(title);
    if (item.detail !== undefined) {
      const detail = document.createElement('span');
      detail.className = 'q-pick-detail';
      detail.textContent = item.detail;
      button.append(detail);
    }
    button.addEventListener('click', () => {
      onPick(index);
    });
    return button;
  });
  const list = document.createElement('ul');
  list.className = 'q-pick-list';
  list.setAttribute('aria-label', label);
  list.append(
    ...buttons.map((button) => {
      const entry = document.createElement('li');
      entry.append(button);
      return entry;
    }),
  );
  list.addEventListener('keydown', (event) => {
    const move = MOVES[event.key];
    const at = buttons.findIndex((button) => button === document.activeElement);
    if (move !== undefined && at !== -1) {
      event.preventDefault();
      buttons[move(at, buttons.length - 1)]?.focus();
    }
  });
  return list;
}
