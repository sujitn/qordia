/**
 * The kit's look. Each `--q-*` variable may be set by the page, or later by a theme, and falls
 * back to the system's colours.
 */
const CSS = `
:root {
  color-scheme: light dark;
  font: 14px/1.4 var(--q-font, system-ui, sans-serif);
  color: var(--q-text, CanvasText);
  background: var(--q-surface, Canvas);
}
body { margin: 0; }
.q-heading { margin: 0; padding: 12px 16px 0; font-size: 1.1em; font-weight: 600; }
.q-muted { margin: 0; padding: 0 16px 8px; opacity: 0.7; }
.q-flat {
  border: 0;
  border-radius: var(--q-radius, 6px);
  background: none;
  color: inherit;
  font: inherit;
  cursor: pointer;
}
.q-flat:hover, .q-flat:focus-visible {
  background: var(--q-hover, color-mix(in srgb, currentColor 10%, transparent));
  outline: none;
}
.q-flat:focus-visible { box-shadow: inset 0 0 0 2px var(--q-accent, Highlight); }
.q-pick-list { list-style: none; margin: 0; padding: 0 8px; }
.q-pick-list button {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  width: 100%;
  padding: 8px;
  text-align: start;
}
.q-pick-detail { font-size: 0.9em; opacity: 0.7; }
.q-actions { display: flex; justify-content: flex-end; padding: 8px 16px 12px; }
.q-button {
  padding: 6px 14px;
  border: 1px solid var(--q-border, GrayText);
  border-radius: var(--q-radius, 6px);
  background: none;
  color: inherit;
  font: inherit;
  cursor: pointer;
}
.q-button:focus-visible, .q-toast-close:focus-visible {
  outline: 2px solid var(--q-accent, Highlight);
  outline-offset: 1px;
}
.q-toast {
  padding: 10px 12px;
  border: 1px solid var(--q-border, GrayText);
  border-radius: var(--q-radius, 6px);
  background: var(--q-surface, Canvas);
}
.q-toast header { display: flex; align-items: baseline; gap: 8px; }
.q-toast-from { flex: 1; font-size: 0.85em; opacity: 0.7; }
.q-toast-close {
  padding: 0 4px;
  border: 0;
  background: none;
  color: inherit;
  font: inherit;
  cursor: pointer;
}
.q-toast h2, .q-toast p {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  overflow: hidden;
  overflow-wrap: anywhere;
}
.q-toast h2 { margin: 2px 0; font-size: 1em; font-weight: 600; -webkit-line-clamp: 2; }
.q-toast p { margin: 0; white-space: pre-line; -webkit-line-clamp: 4; }
.q-toast .q-actions { gap: 8px; padding: 8px 0 0; }
`;

let sheet: CSSStyleSheet | undefined;

/**
 * Gives the page the kit's look, once, then `own`, the page's styles, on top of it. Stylesheets
 * are adopted, so a content security policy that refuses inline styles does not stop them.
 */
export function adoptKit(own?: string): void {
  if (sheet === undefined) {
    sheet = new CSSStyleSheet();
    sheet.replaceSync(CSS);
  }
  const sheets = document.adoptedStyleSheets.includes(sheet) ? [] : [sheet];
  if (own !== undefined) {
    const page = new CSSStyleSheet();
    page.replaceSync(own);
    sheets.push(page);
  }
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, ...sheets];
}
