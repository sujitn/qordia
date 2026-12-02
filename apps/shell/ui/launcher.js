// The built-in launcher: lists the desk's apps and launches them through the `qordia` plugin.
// It becomes a module in M6.

/** @typedef {{ appId: string, title: string }} AppSummary */

const list = /** @type {HTMLUListElement} */ (document.querySelector('#apps'));
const note = /** @type {HTMLParagraphElement} */ (document.querySelector('#status'));

/**
 * Calls a command of the `qordia` plugin.
 * @param {string} command
 * @param {Record<string, unknown>} [args]
 */
function invoke(command, args) {
  return window.__TAURI_INTERNALS__.invoke(`plugin:qordia|${command}`, args);
}

/** @param {unknown} error */
function describe(error) {
  return typeof error === 'object' && error !== null && 'message' in error
    ? String(error.message)
    : String(error);
}

/** @param {AppSummary} app */
function entry(app) {
  const button = document.createElement('button');
  button.textContent = app.title;
  button.addEventListener('click', () => {
    note.textContent = `Opening ${app.title}…`;
    invoke('launch_app', { appId: app.appId }).then(
      () => (note.textContent = ''),
      (/** @type {unknown} */ error) => (note.textContent = describe(error)),
    );
  });
  const item = document.createElement('li');
  item.append(button);
  return item;
}

invoke('list_apps').then(
  (apps) => {
    list.replaceChildren(.../** @type {AppSummary[]} */ (apps).map(entry));
    note.textContent = '';
  },
  (/** @type {unknown} */ error) => (note.textContent = describe(error)),
);
