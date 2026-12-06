// @vitest-environment happy-dom
import { describe, expect, it, vi } from 'vitest';

import { adoptKit, pickList, toast } from './index';

describe('pickList', () => {
  const items = [{ title: 'Chart' }, { title: 'Chart', detail: 'Window 2' }, { title: 'Ladder' }];

  it('is a named list of buttons, and a click picks one', () => {
    const picked = vi.fn();
    const list = pickList(items, 'Apps', picked);
    expect(list.getAttribute('aria-label')).toBe('Apps');
    const buttons = [...list.querySelectorAll('button')];
    expect(buttons.map((button) => button.textContent)).toEqual([
      'Chart',
      'ChartWindow 2',
      'Ladder',
    ]);
    buttons[1]?.click();
    expect(picked).toHaveBeenCalledWith(1);
  });

  it('moves between the items with the arrow keys, Home and End', () => {
    const list = pickList(items, 'Apps', vi.fn());
    document.body.replaceChildren(list);
    const buttons = [...list.querySelectorAll('button')];
    const focused = (): number => buttons.findIndex((button) => button === document.activeElement);
    const press = (key: string): void => {
      document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
    };
    buttons[0]?.focus();
    const moves = ['ArrowUp', 'ArrowDown', 'Home', 'End', 'ArrowDown', 'Tab'];
    const visited = moves.map((key) => {
      press(key);
      return focused();
    });
    expect(visited).toEqual([2, 0, 0, 2, 0, 0]);
  });
});

describe('adoptKit', () => {
  it('adopts its stylesheet once', () => {
    adoptKit();
    adoptKit();
    expect(document.adoptedStyleSheets).toHaveLength(1);
  });
});

describe('toast', () => {
  it('shows who it is from, its text and its buttons, and calls back when one is pressed', () => {
    const [closed, pressed] = [vi.fn(), vi.fn()];
    const actions = [{ title: 'Ticket', onClick: pressed }];
    const card = toast({ from: 'Blotter', title: 'Filled', body: '100 AAPL', actions }, closed);
    const parts = ['.q-toast-from', 'h2', 'p', '.q-button'].map(
      (part) => card.querySelector(part)?.textContent,
    );
    expect(parts).toEqual(['Blotter', 'Filled', '100 AAPL', 'Ticket']);
    card.querySelector<HTMLButtonElement>('.q-button')?.click();
    expect(pressed).toHaveBeenCalledOnce();
    const close = card.querySelector<HTMLButtonElement>('.q-toast-close');
    expect(close?.getAttribute('aria-label')).toBe('Close');
    close?.click();
    expect(closed).toHaveBeenCalledOnce();
  });

  it('leaves out the body and the row of buttons it does not have', () => {
    const card = toast({ from: 'Blotter', title: 'Rejected', actions: [] }, vi.fn());
    expect(card.querySelector('p')).toBeNull();
    expect(card.querySelector('.q-actions')).toBeNull();
  });
});
