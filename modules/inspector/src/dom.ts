/** What a table cell holds. A string is text, never markup: what apps send shows as it is. */
export type Cell = string | Node;

/** An element `tag` holding `children`. */
export function element(tag: string, ...children: Cell[]): HTMLElement {
  const made = document.createElement(tag);
  made.append(...children);
  return made;
}

/** A table with `headings` over `rows`, or `none` when there are no rows. */
export function table(headings: string[], rows: Cell[][], none: string): HTMLElement {
  if (rows.length === 0) {
    return element('p', none);
  }
  const head = element('tr', ...headings.map((heading) => element('th', heading)));
  const body = rows.map((cells) => element('tr', ...cells.map((cell) => element('td', cell))));
  return element('table', element('thead', head), element('tbody', ...body));
}

/** A section of the page headed `heading`, which holds `body`. */
export function section(heading: string, body: HTMLElement): HTMLElement {
  const made = element('section', element('h2', heading), body);
  made.className = 'q-inspector-section';
  return made;
}

/** `texts`, each on lines of its own. */
export function lines(texts: string[]): Cell {
  if (texts.length === 0) {
    return '';
  }
  const made = element('div', ...texts.map((text) => element('div', text)));
  made.className = 'q-inspector-lines';
  return made;
}
