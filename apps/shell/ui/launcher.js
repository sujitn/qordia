// The built-in launcher: lists the desk's apps and launches them through the `qordia` plugin, or
// signs the user in first. It becomes a module in M6.

/** @typedef {{ appId: string, title: string }} AppSummary */

/** Why the user has to sign in, by the state of their session. */
const REASONS = {
  signedOut: 'Sign in to open your apps.',
  locked: 'The desk is locked, as nobody has used it for a while.',
  expired: 'Your session has ended.',
};

const heading = /** @type {HTMLHeadingElement} */ (document.querySelector('h1'));
const list = /** @type {HTMLUListElement} */ (document.querySelector('#choices'));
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

/** @param {unknown} error */
function report(error) {
  note.textContent = describe(error);
}

/**
 * @param {string} title
 * @param {HTMLLIElement[]} choices
 * @param {string} text
 */
function show(title, choices, text) {
  heading.textContent = title;
  list.replaceChildren(...choices);
  note.textContent = text;
}

/**
 * @param {string} text
 * @param {() => void} choose
 */
function choice(text, choose) {
  const button = document.createElement('button');
  button.textContent = text;
  button.addEventListener('click', choose);
  const item = document.createElement('li');
  item.append(button);
  return item;
}

/** @param {AppSummary} app */
function launch(app) {
  note.textContent = `Opening ${app.title}…`;
  invoke('launch_app', { appId: app.appId }).then(() => (note.textContent = ''), report);
}

async function showApps() {
  const apps = /** @type {AppSummary[]} */ (await invoke('list_apps'));
  const choices = apps.map((app) =>
    choice(app.title, () => {
      launch(app);
    }),
  );
  show('Apps', choices, '');
}

/** Signs the user in, then shows what comes of it. */
async function signIn() {
  const cancel = choice('Cancel', () => {
    invoke('cancel_sign_in').catch(report);
  });
  show('Sign in', [cancel], 'Continue in your browser.');
  const problem = await invoke('sign_in').then(() => '', describe);
  await showSession(problem);
}

/**
 * Shows the apps, or the way in to them.
 * @param {string} [problem] why the last sign-in failed, if it did
 */
async function showSession(problem) {
  const session = /** @type {'active' | keyof typeof REASONS} */ (await invoke('get_session'));
  if (session === 'active') {
    await showApps();
    return;
  }
  const choices = [
    choice('Sign in', () => {
      signIn().catch(report);
    }),
  ];
  if (session !== 'signedOut') {
    const signOut = choice('Sign out', () => {
      invoke('sign_out').catch(report);
    });
    choices.push(signOut);
  }
  show('Sign in', choices, problem || REASONS[session]);
}

showSession().catch(report);
