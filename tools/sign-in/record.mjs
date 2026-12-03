// Records everything the runtime sends a page, over the DevTools protocol: the answers to its
// calls, and the scripts that bring it events.

/** @typedef {{ requestId?: string, scriptId?: string }} Params */
/** @typedef {{ body?: string, scriptSource?: string }} Content */
/** @typedef {{ method?: string, params?: Params, result?: Content }} Message */

/** What to ask for once DevTools reports that the page got something. */
const CONTENT = new Map([
  ['Network.loadingFinished', 'Network.getResponseBody'],
  ['Debugger.scriptParsed', 'Debugger.getScriptSource'],
]);

/**
 * Starts to record what `target` gets. The function it returns gives what came so far, as text.
 * @param {import('../runtime/devtools.mjs').Page} target
 * @returns {Promise<() => string>}
 */
export async function record(target) {
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  /** @type {string[]} */
  const got = [];
  let id = 0;
  /**
   * @param {string} method
   * @param {Params} [params]
   */
  const send = (method, params) => {
    id += 1;
    socket.send(JSON.stringify({ id, method, params }));
  };
  socket.onmessage = (event) => {
    /** @type {unknown} */
    const parsed = JSON.parse(String(event.data));
    const { method, params, result } = /** @type {Message} */ (parsed);
    got.push(result?.body ?? result?.scriptSource ?? '');
    const content = CONTENT.get(method ?? '');
    if (content) {
      send(content, params);
    }
  };
  await new Promise((open, fail) => {
    socket.onopen = open;
    socket.onerror = fail;
  });
  send('Network.enable');
  send('Debugger.enable');
  return () => got.join('\n');
}
