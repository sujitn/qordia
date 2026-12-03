import type { DesktopAgent } from '@finos/fdc3-standard';

/** The page's `window.fdc3`, once it has one. */
export function agent(): Promise<DesktopAgent> {
  const { fdc3 } = window;
  if (fdc3) {
    return Promise.resolve(fdc3);
  }
  return new Promise((resolve) => {
    const ready = (): void => {
      if (window.fdc3) {
        resolve(window.fdc3);
      }
    };
    window.addEventListener('fdc3Ready', ready, { once: true });
  });
}
