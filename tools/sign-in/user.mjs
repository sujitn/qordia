// A user at the sign-in provider's pages.

/** The address a page's form goes to, and what the provider wants in it. */
const FORM = /action="([^"]+)"[^]*name="prompt" value="(\w+)"/;

/**
 * Signs `name` in on `page`, and goes back to the desk.
 * @param {string} page
 * @param {string} name
 */
export async function signIn(page, name) {
  const visit = browser();
  let url = page;
  let body;
  // A page for the name and one for consent, with redirects around them.
  for (let step = 0; step < 12; step += 1) {
    const { to, html } = await visit(url, body);
    const [, action, prompt] = FORM.exec(html) ?? [];
    const next = to ?? action;
    if (next === undefined) {
      return;
    }
    body = prompt ? new URLSearchParams({ prompt, login: name, password: 'any' }) : undefined;
    url = new URL(next, url).href;
  }
  throw new Error(`the provider keeps asking at ${url}`);
}

/** A browser that keeps cookies. It gives the page at an address, or where that redirects. */
function browser() {
  /** @type {Map<string, string>} */
  const cookies = new Map();
  /**
   * @param {string} url
   * @param {URLSearchParams} [body] the form to send
   */
  return async (url, body) => {
    const cookie = [...cookies].map((pair) => pair.join('=')).join('; ');
    const form = body ? { method: 'POST', body } : {};
    const response = await fetch(url, { ...form, redirect: 'manual', headers: { cookie } });
    for (const set of response.headers.getSetCookie()) {
      const [key = '', value = ''] = (set.split(';')[0] ?? '').split('=');
      cookies.set(key, value);
    }
    return { to: response.headers.get('location') ?? undefined, html: await response.text() };
  };
}
