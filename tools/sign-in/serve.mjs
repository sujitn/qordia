// The sign-in provider and the user's browser of a test, for a desk in the real runtime.
import { createServer } from 'node:http';
import { text } from 'node:stream/consumers';

import { evaluate, until } from '../runtime/devtools.mjs';
import { listen } from '../runtime/launch.mjs';
import { createProvider } from './provider.mjs';

/** In the launcher's address. */
export const LAUNCHER = 'tauri.localhost';

/** @typedef {import('../runtime/devtools.mjs').Page} Page */

/**
 * Starts both. The browser gives `visit` the address of each page that the desk opens. Run the desk
 * with the `env` that comes back.
 * @param {(page: string) => unknown} visit
 * @param {(user: string) => boolean} [knows] whether a user may use the provider
 */
export async function serveSignIn(visit, knows) {
  const idp = createServer();
  const issuer = `http://127.0.0.1:${String(await listen(idp))}`;
  const provider = createProvider(issuer, knows);
  idp.on('request', (request, response) => void provider.callback()(request, response));
  const browser = createServer((request, response) => {
    text(request).then(visit).catch(console.error);
    response.end();
  });
  const QORDIA_TEST_BROWSER = `http://127.0.0.1:${String(await listen(browser))}`;
  const close = () => {
    idp.close();
    browser.close();
  };
  return { issuer, provider, env: { QORDIA_TEST_BROWSER }, close };
}

/**
 * Waits for the launcher to ask the user to sign in, and does.
 * @param {Page} launcher
 */
export async function clickSignIn(launcher) {
  await until(launcher, "document.querySelector('button')?.textContent === 'Sign in'", 10_000);
  await evaluate(launcher, "document.querySelector('button').click()");
}
