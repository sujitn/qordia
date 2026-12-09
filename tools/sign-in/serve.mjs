// The sign-in provider and the user's browser of a test, for a desk in the real runtime.
import { createServer } from 'node:http';
import { text } from 'node:stream/consumers';

import { evaluate, until } from '../runtime/devtools.mjs';
import { listen } from '../runtime/launch.mjs';
import { createProvider } from './provider.mjs';

/** In the sign-in page's address. */
export const SIGN_IN_PAGE = 'tauri.localhost';

/** @typedef {import('../runtime/devtools.mjs').Page} Page */

/**
 * Starts both. The browser gives `visit` the address of each page that the desk opens. Run the desk
 * with the `env` that comes back.
 *
 * The provider is at `address`. Its `issuer` is the same, unless it is `named`, for a provider that
 * desks reach through a proxy, which passes the name on in `X-Forwarded-Host` and
 * `X-Forwarded-Proto`. The browser still visits it at `address`.
 * @param {(page: string) => unknown} visit
 * @param {(user: string) => boolean} [knows] whether a user may use the provider
 * @param {string} [named] such as `https://idp.example`
 */
export async function serveSignIn(visit, knows, named) {
  const idp = createServer();
  const address = `http://127.0.0.1:${String(await listen(idp))}`;
  const issuer = named ?? address;
  const provider = createProvider(issuer, knows);
  provider.proxy = named !== undefined;
  idp.on('request', (request, response) => void provider.callback()(request, response));
  const browser = createServer((request, response) => {
    text(request)
      .then((page) => visit(page.replace(issuer, address)))
      .catch(console.error);
    response.end();
  });
  const QORDIA_TEST_BROWSER = `http://127.0.0.1:${String(await listen(browser))}`;
  const close = () => {
    idp.close();
    browser.close();
  };
  return { issuer, address, provider, env: { QORDIA_TEST_BROWSER }, close };
}

/**
 * Waits for the sign-in page to ask the user to sign in, and does.
 * @param {Page} page
 */
export async function clickSignIn(page) {
  await until(page, "document.querySelector('button')?.textContent === 'Sign in'", 10_000);
  await evaluate(page, "document.querySelector('button').click()");
}
