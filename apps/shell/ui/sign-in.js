// The sign-in page: signs the user in to the desk through the `qordia` plugin, or out.

/** Why the user has to sign in, by the state of their session. */
const REASONS = {
  signedOut: 'Sign in to open your apps.',
  locked: 'The desk is locked, as nobody has used it for a while.',
  expired: 'Your session has ended.',
};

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
 * @param {HTMLLIElement[]} choices
 * @param {string} text
 */
function show(choices, text) {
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

/** Signs the user in, then shows what comes of it. */
async function signIn() {
  const cancel = choice('Cancel', () => {
    invoke('cancel_sign_in').catch(report);
  });
  show([cancel], 'Continue in your browser.');
  const problem = await invoke('sign_in').then(() => '', describe);
  await showSession(problem);
}

/**
 * Shows the way in to the desk, or that the user is in. The desk closes the page once they are.
 * @param {string} [problem] why the last sign-in failed, if it did
 */
async function showSession(problem) {
  const session = /** @type {'active' | keyof typeof REASONS | null} */ (
    await invoke('get_session')
  );
  // `null` is a desk nobody signs in to.
  if (session === 'active' || session === null) {
    show([], 'You are signed in to the desk.');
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
  show(choices, problem || REASONS[session]);
}

showSession().catch(report);
