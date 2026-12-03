// The built-in intent resolver: shows the apps that can handle an intent and gives the user's
// pick to the `qordia` plugin. Escape or Cancel declines. It becomes a module in M6.

const list = /** @type {HTMLUListElement} */ (document.querySelector('#choices'));
const cancel = /** @type {HTMLButtonElement} */ (document.querySelector('#cancel'));

let answered = false;

/**
 * Answers the choice this window shows, once, which closes it.
 * @param {number | null} index the pick, or `null` to decline
 */
function answer(index) {
  if (answered) {
    return;
  }
  answered = true;
  window.__TAURI_INTERNALS__
    .invoke('plugin:qordia|answer_choice', { index })
    .catch((/** @type {unknown} */ error) => {
      console.error('Qordia: the intent resolver could not answer', error);
    });
}

/**
 * @param {Choice} choice
 * @param {number} index
 */
function entry(choice, index) {
  const title = document.createElement('strong');
  title.textContent = choice.title;
  const detail = document.createElement('small');
  detail.textContent = choice.running ? `${choice.label} · open window` : choice.label;
  const button = document.createElement('button');
  button.append(title, document.createElement('br'), detail);
  button.addEventListener('click', () => {
    answer(index);
  });
  const item = document.createElement('li');
  item.append(button);
  return item;
}

list.replaceChildren(...(window.__QORDIA_CHOICES__ ?? []).map(entry));
cancel.addEventListener('click', () => {
  answer(null);
});
document.addEventListener('keydown', (event) => {
  if (event.key === 'Escape') {
    answer(null);
  }
});
