// Records what passes between the runtime and a page, over the DevTools protocol: what the page
// sends, the answers to its calls, and the scripts that bring it events.
import { setTimeout as sleep } from 'node:timers/promises';

import { pages } from './devtools.mjs';

/** @typedef {{ requestId?: string, scriptId?: string, request?: { postData?: string } }} Params */
/** @typedef {{ body?: string, base64Encoded?: boolean, scriptSource?: string }} Content */
/** @typedef {{ id?: number, method?: string, params?: Params, result?: Content }} Message */

/** What to ask for once DevTools reports that the page got something. */
const CONTENT = new Map([
  ['Network.loadingFinished', 'Network.getResponseBody'],
  ['Debugger.scriptParsed', 'Debugger.getScriptSource'],
]);

/** How often `recordDesk` looks for pages that have opened since, in ms. */
const EVERY = 250;

/**
 * The text in `result`: the body of an answer, or a script.
 * @param {Content} [result]
 */
function contentOf(result = {}) {
  const { body = '', base64Encoded, scriptSource = '' } = result;
  return base64Encoded ? Buffer.from(body, 'base64').toString() : body || scriptSource;
}

/**
 * Starts to record what `target` sends and gets. The function it returns gives what passed so far,
 * as text.
 * @param {import('./devtools.mjs').Page} target
 * @returns {Promise<() => string>}
 */
export async function record(target) {
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  /** @type {string[]} */
  const got = [];
  let id = 0;
  /** What to do when each call that waits for its reply gets it, by the call's id. */
  const waiting = new Map(/** @type {[number, () => void][]} */ ([]));
  /**
   * Calls `method`, and returns when DevTools replies.
   * @param {string} method
   * @param {Params} [params]
   * @returns {Promise<void>}
   */
  const send = (method, params) => {
    id += 1;
    socket.send(JSON.stringify({ id, method, params }));
    return new Promise((replied) => waiting.set(id, replied));
  };
  socket.onmessage = (event) => {
    /** @type {unknown} */
    const parsed = JSON.parse(String(event.data));
    const message = /** @type {Message} */ (parsed);
    got.push(message.params?.request?.postData ?? contentOf(message.result));
    waiting.get(message.id ?? 0)?.();
    waiting.delete(message.id ?? 0);
    const content = CONTENT.get(message.method ?? '');
    if (content) {
      void send(content, message.params);
    }
  };
  await new Promise((open, fail) => {
    socket.onopen = open;
    socket.onerror = fail;
  });
  await Promise.all([send('Network.enable'), send('Debugger.enable')]);
  return () => got.join('\n');
}

/**
 * Records what passes between the runtime and each page of the desk whose DevTools are at `port`,
 * from when the page is found. `stop` ends the search for pages and gives what passed, as text.
 * @param {number} port
 */
export function recordDesk(port) {
  /** @type {Map<string, Promise<() => string>>} */
  const records = new Map();
  /** @param {import('./devtools.mjs').Page} target */
  const watch = (target) => {
    const recording = records.get(target.id) ?? record(target).catch(() => () => '');
    records.set(target.id, recording);
    return recording;
  };
  let stopped = false;
  const search = async () => {
    // Each pass waits a while, and the desk's test ends.
    while (!stopped) {
      for (const target of await pages(port)) {
        if (target.type === 'page' && !records.has(target.id)) {
          void watch(target);
        }
      }
      await sleep(EVERY);
    }
  };
  const searching = search();
  return {
    /**
     * Waits until it records what `target` sends and gets.
     * @param {import('./devtools.mjs').Page} target
     */
    async watch(target) {
      await watch(target);
    },
    async stop() {
      stopped = true;
      await searching;
      const texts = await Promise.all([...records.values()].map(async (got) => (await got)()));
      return texts.join('\n');
    },
  };
}
