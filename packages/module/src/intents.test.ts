import { type DeskEvent, QordiaError } from '@qordia/protocol';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { type ChoiceRequest, createIntents } from './intents';
import { fakePage } from './page.fixture';

const requester = { appId: 'blotter', title: 'Blotter' };
const choices = [
  { intent: 'ViewChart', displayName: 'View Chart', app: { appId: 'chart', title: 'Chart' } },
];
const requested = (id: number, context?: Record<string, unknown>): DeskEvent => ({
  type: 'choice.requested',
  id,
  requester,
  choices,
  ...(context === undefined ? {} : { context }),
});

/** A module page, whose `listen_choices` fails with `refusal`. */
const page = (refusal?: QordiaError) => fakePage(refusal ? { listen_choices: refusal } : {});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('ctx.intents.onChoose', () => {
  it('asks the handler each choice, with its context, and answers with its pick', async () => {
    const { connection, calls, hear } = page();
    const handler = vi.fn<(request: ChoiceRequest) => Promise<number>>(() => Promise.resolve(0));
    await createIntents(connection).onChoose(handler);

    hear(requested(7, { type: 'fdc3.instrument' }));
    hear(requested(8));

    await vi.waitFor(() => {
      expect(calls.filter(([command]) => command === 'answer_choice')).toHaveLength(2);
    });
    expect(handler.mock.calls.map(([request]) => request)).toEqual([
      { requester, choices, context: { type: 'fdc3.instrument' } },
      { requester, choices },
    ]);
    expect(calls).toEqual([
      ['listen_choices', { listening: true }],
      ['answer_choice', { id: 7, index: 0 }],
      ['answer_choice', { id: 8, index: 0 }],
    ]);
  });

  it('aborts a choice the runtime cancels, and does not answer it', async () => {
    const { connection, calls, hear } = page();
    let cancelled: AbortSignal | undefined;
    await createIntents(connection).onChoose(
      (_request, signal) =>
        new Promise((resolve) => {
          cancelled = signal;
          signal.addEventListener('abort', () => {
            resolve(null);
          });
        }),
    );

    hear(requested(3));
    hear({ type: 'choice.cancelled', id: 3 });
    hear({ type: 'choice.cancelled', id: 4 });

    await vi.waitFor(() => {
      expect(cancelled?.aborted).toBe(true);
    });
    expect(calls).toEqual([['listen_choices', { listening: true }]]);
  });

  it('answers that the user cancelled when the handler fails', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const { connection, calls, hear } = page();
    await createIntents(connection).onChoose(() => Promise.reject(new Error('bug')));

    hear(requested(5));

    await vi.waitFor(() => {
      expect(calls).toContainEqual(['answer_choice', { id: 5, index: null }]);
    });
    expect(error).toHaveBeenCalledWith(
      'Qordia: the intent resolver failed, so the choice is cancelled',
      new Error('bug'),
    );
  });
});

describe('an onChoose listener', () => {
  it('stops listening when unsubscribed, and aborts the choice it was asking', async () => {
    const { connection, calls, hear, unwatched } = page();
    let cancelled: AbortSignal | undefined;
    const listener = await createIntents(connection).onChoose((_request, signal) => {
      cancelled = signal;
      return new Promise(() => undefined);
    });
    hear(requested(2));

    await listener.unsubscribe();

    expect(cancelled?.aborted).toBe(true);
    expect(calls.at(-1)).toEqual(['listen_choices', { listening: false }]);
    expect(unwatched).toHaveBeenCalledOnce();
  });

  it('rejects, and stops watching, when the module may not resolve intents', async () => {
    const refusal = new QordiaError({
      code: 'permission_denied',
      message: 'module `acme.dock` needs the `intents.resolve` permission',
    });
    const { connection, unwatched } = page(refusal);

    await expect(createIntents(connection).onChoose(() => Promise.resolve(0))).rejects.toBe(
      refusal,
    );
    expect(unwatched).toHaveBeenCalledOnce();
  });
});

describe('module listeners', () => {
  const stops = (calls: [string, unknown][]) =>
    calls.filter(([, args]) => (args as { listening?: boolean }).listening === false);

  it('keep the runtime listening until the last one unsubscribes', async () => {
    const { connection, calls, hear } = page();
    const intents = createIntents(connection);
    const [first, second] = [
      vi.fn(() => Promise.resolve(null)),
      vi.fn(() => Promise.resolve(null)),
    ];
    const one = await intents.onChoose(first);
    const two = await intents.onChoose(second);
    await one.unsubscribe();
    await one.unsubscribe();
    hear(requested(1));
    expect([first.mock.calls.length, second.mock.calls.length, stops(calls).length]).toEqual([
      0, 1, 0,
    ]);
    await two.unsubscribe();
    expect(stops(calls)).toEqual([['listen_choices', { listening: false }]]);
  });

  it('stop hearing even when the runtime cannot be told', async () => {
    const { connection, hear } = page();
    const refused = new QordiaError({ code: 'unavailable', message: 'the runtime has gone' });
    const failing = {
      ...connection,
      invoke: <T>(command: string, args?: Record<string, unknown>): Promise<T> =>
        args?.['listening'] === false
          ? Promise.reject(refused)
          : connection.invoke<T>(command, args),
    };
    const handler = vi.fn(() => Promise.resolve(null));
    const listener = await createIntents(failing).onChoose(handler);
    await expect(listener.unsubscribe()).rejects.toBe(refused);
    hear(requested(1));
    expect(handler).not.toHaveBeenCalled();
  });
});
