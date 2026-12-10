// A minimal client for the DevTools protocol of the runtime's webviews: WebView2 serves it when
// the runtime starts with `--remote-debugging-port` in WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS.
import { setTimeout as sleep } from 'node:timers/promises';

/** @typedef {{ id: string, type: string, url: string, webSocketDebuggerUrl: string }} Page */
/** @typedef {{ result?: { value?: unknown }, exceptionDetails?: unknown }} Evaluated */
/** @typedef {{ instanceId: string, position: unknown, size: unknown }} WindowInfo */
/**
 * A message from a page: the reply to a command, with its `id`, or an event, with its `method`.
 * @typedef {{ id?: number, method?: string, error?: { message: string }, result?: Evaluated }} Reply
 */

/**
 * Calls `check` four times a second until it returns something, for up to `timeout` ms.
 * @template T
 * @param {() => Promise<T | undefined>} check
 * @param {number} timeout
 * @param {string} missing what failed to happen, for the error
 * @returns {Promise<T>}
 */
export async function poll(check, timeout, missing) {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    const found = await check();
    if (found !== undefined) {
      return found;
    }
    await sleep(250);
  }
  throw new Error(`${missing} within ${String(timeout / 1000)} s`);
}

/**
 * The first page whose URL contains `part` and whose id is not in `skip`, once one is open.
 * @param {number} port
 * @param {string} part
 * @param {number} timeout
 * @param {Set<string>} [skip]
 */
export function page(port, part, timeout, skip = new Set()) {
  const find = async () =>
    (await pages(port)).find((p) => p.type === 'page' && p.url.includes(part) && !skip.has(p.id));
  return poll(find, timeout, `no window opened a page at ${part}`);
}

/**
 * The page of the app at `part`, once it can call the runtime.
 * @param {number} port
 * @param {string} part
 * @param {Set<string>} [skip] the ids of pages that are not it
 */
export async function openApp(port, part, skip) {
  const target = await page(port, part, 60_000, skip);
  await until(target, "typeof fdc3 === 'object' && typeof __QORDIA__ === 'object'", 10_000);
  return target;
}

/**
 * Waits until no page has a URL that contains `part`.
 * @param {number} port
 * @param {string} part
 * @param {number} timeout
 */
export async function closed(port, part, timeout) {
  const check = async () =>
    (await pages(port)).some((p) => p.url.includes(part)) ? undefined : true;
  await poll(check, timeout, `the pages at ${part} did not close`);
}

/**
 * @param {number} port
 * @returns {Promise<Page[]>}
 */
export async function pages(port) {
  try {
    const response = await fetch(`http://127.0.0.1:${String(port)}/json/list`);
    return /** @type {Page[]} */ (await response.json());
  } catch {
    // WebView2 has not started yet.
    return [];
  }
}

/**
 * Waits until `expression` is true in the page, not in the empty one a window opens with.
 * @param {Page} target
 * @param {string} expression
 * @param {number} timeout
 */
export async function until(target, expression, timeout) {
  const loaded = `location.href !== 'about:blank' && (${expression})`;
  const check = async () => ((await evaluate(target, loaded)) === true ? true : undefined);
  await poll(check, timeout, `${expression} was not true`);
}

/**
 * Evaluates `expression` in the page, awaits it if it is a promise, and returns its value as
 * JSON gives it. Throws if it throws, or if the page gives no answer within `timeout` ms.
 * @param {Page} target
 * @param {string} expression
 * @param {number} [timeout]
 */
export async function evaluate(target, expression, timeout = 30_000) {
  const params = { expression, awaitPromise: true, returnByValue: true };
  return outcome(await command(target, 'Runtime.evaluate', params, timeout), expression);
}

/**
 * Sends the page the command `method` with `params`, and returns the first message `answers`
 * takes for its answer: by default, the reply to it. Throws if none comes within `timeout` ms.
 * @param {Page} target
 * @param {string} method
 * @param {Record<string, unknown>} params
 * @param {number} timeout
 * @param {(message: Reply) => boolean} [answers]
 * @returns {Promise<Reply>}
 */
export async function command(target, method, params, timeout, answers = (it) => it.id === 1) {
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  /** @type {NodeJS.Timeout | undefined} */
  let timer;
  try {
    return await new Promise((resolve, reject) => {
      /** @param {string} why */
      const fail = (why) => {
        reject(new Error(`${why}, sending ${method} ${JSON.stringify(params).slice(0, 80)}`));
      };
      timer = setTimeout(fail, timeout, `no answer within ${String(timeout / 1000)} s`);
      socket.onopen = () => {
        socket.send(JSON.stringify({ id: 1, method, params }));
      };
      socket.onerror = () => {
        fail(`cannot reach the page at ${target.url}`);
      };
      socket.onclose = () => {
        fail('the page went away');
      };
      socket.onmessage = (event) => {
        /** @type {unknown} */
        const parsed = JSON.parse(String(event.data));
        const message = /** @type {Reply} */ (parsed);
        if (answers(message)) {
          resolve(message);
        }
      };
    });
  } finally {
    clearTimeout(timer);
    socket.onclose = null;
    socket.close();
  }
}

/**
 * @param {Reply} reply
 * @param {string} expression
 */
function outcome({ error, result }, expression) {
  if (error || result?.exceptionDetails) {
    const why = error?.message ?? JSON.stringify(result?.exceptionDetails);
    throw new Error(`${expression.slice(0, 80)} failed: ${why}`);
  }
  return result?.result?.value;
}

/**
 * Calls a command as the page's app does.
 * @param {Page} target
 * @param {string} command
 * @param {Record<string, unknown>} [args]
 */
export function call(target, command, args) {
  return evaluate(target, invoke(command, args));
}

/**
 * The window of the page's app.
 * @param {Page} target
 * @returns {Promise<WindowInfo>}
 */
export async function info(target) {
  return /** @type {WindowInfo} */ (await call(target, 'current_window'));
}

/**
 * The script that calls a command.
 * @param {string} command
 * @param {Record<string, unknown>} [args]
 */
export function invoke(command, args = {}) {
  return `__QORDIA__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`;
}
