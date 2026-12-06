/**
 * Qordia's intent resolver: when more than one app or window can handle an intent, it asks the
 * user which, one choice at a time.
 *
 * @packageDocumentation
 */
import { type Choice, type ChoiceRequest, type ThisWindow, defineModule } from '@qordia/module';
import { adoptKit, pickList } from '@qordia/ui-kit';

/** Where `choice` would go, told apart from the others. */
function place(choice: Choice): string {
  const { window } = choice;
  if (window === undefined) {
    return `${choice.displayName} · new window`;
  }
  const parts = [choice.displayName, `window ${String(window.ordinal)}`];
  if (window.channel !== null) {
    parts.push(window.channel);
  }
  if (window.focused) {
    parts.push('in use');
  }
  return parts.join(' · ');
}

/** Shows `request`, whose answer goes to `answer`. */
function render(request: ChoiceRequest, answer: (index: number | null) => void): void {
  const heading = document.createElement('h1');
  heading.className = 'q-heading';
  heading.textContent = 'Open with';
  const from = document.createElement('p');
  from.className = 'q-muted';
  from.textContent = `From ${request.requester.title}`;
  const items = request.choices.map((choice) => ({
    title: choice.app.title,
    detail: place(choice),
  }));
  const cancel = document.createElement('button');
  cancel.type = 'button';
  cancel.className = 'q-button';
  cancel.textContent = 'Cancel';
  cancel.addEventListener('click', () => {
    answer(null);
  });
  const actions = document.createElement('div');
  actions.className = 'q-actions';
  actions.append(cancel);
  document.body.replaceChildren(heading, from, pickList(items, 'Apps', answer), actions);
}

/** Puts `window` in the middle of the primary monitor, clear of the taskbar. */
async function centre(window: ThisWindow): Promise<void> {
  const [primary] = await window.monitors();
  if (primary !== undefined) {
    const { x, y, width, height } = primary.work;
    const position = {
      x: x + (width - globalThis.innerWidth) / 2,
      y: y + (height - globalThis.innerHeight) / 2,
    };
    await window.setBounds({ position });
  }
}

/**
 * Asks the user `request` in `window`: the index of their pick, or `null` once they cancel, with
 * Escape too, or `cancelled` aborts.
 */
async function ask(
  request: ChoiceRequest,
  cancelled: AbortSignal,
  window: ThisWindow,
): Promise<number | null> {
  let answer: (index: number | null) => void = () => undefined;
  const answered = new Promise<number | null>((resolve) => {
    answer = resolve;
  });
  const escape = (event: KeyboardEvent): void => {
    if (event.key === 'Escape') {
      answer(null);
    }
  };
  const abort = (): void => {
    answer(null);
  };
  render(request, answer);
  document.addEventListener('keydown', escape);
  cancelled.addEventListener('abort', abort);
  try {
    await window.show({ focus: true });
    document.querySelector('button')?.focus();
    return await answered;
  } finally {
    document.removeEventListener('keydown', escape);
    cancelled.removeEventListener('abort', abort);
  }
}

export default defineModule({
  async activate({ intents, window }) {
    adoptKit();
    // One choice at a time, in the order they come; the window hides once none waits.
    let turn = Promise.resolve();
    let waiting = 0;
    let shown = false;
    const next = async (request: ChoiceRequest, cancelled: AbortSignal) => {
      if (cancelled.aborted) {
        return null;
      }
      if (!shown) {
        shown = true;
        await centre(window).catch((error: unknown) => {
          console.error('Qordia: the intent resolver could not centre itself', error);
        });
      }
      return ask(request, cancelled, window);
    };
    const done = async (): Promise<void> => {
      waiting -= 1;
      if (waiting === 0) {
        shown = false;
        document.body.replaceChildren();
        await window.hide().catch((error: unknown) => {
          console.error('Qordia: the intent resolver could not hide', error);
        });
      }
    };
    await intents.onChoose((request, cancelled) => {
      waiting += 1;
      const answer = turn.then(() => next(request, cancelled));
      turn = answer.then(done, done);
      return answer;
    });
  },
});
