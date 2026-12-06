// @vitest-environment happy-dom
import { describe, expect, it, vi } from 'vitest';

import { adoptKit, pickList } from './index';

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
