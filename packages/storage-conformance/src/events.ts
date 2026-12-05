import { deepEqual, equal, ok } from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';

import { Limit, isDocumentChanged } from '@qordia/protocol/storage';

import { type Stream, listen, path } from './http';
import { type Check, type Context, create, document } from './service';

/** How long a change may take to reach a stream, and a closed stream to stop counting, in ms. */
const SOON = 10_000;
/** How long a check waits before it asks again for a stream, in ms. */
const AGAIN = 250;

/**
 * A stream of the changes of the user of `token`. Streams that an earlier check closed may still
 * count for a while, so it asks again while the service says the user has too many.
 */
async function opened(context: Context, token: string): Promise<Stream> {
  let stream = await listen(context.url, context.desk, token);
  for (let waited = 0; stream.status === 429 && waited < SOON; waited += AGAIN) {
    stream.close();
    await sleep(AGAIN);
    stream = await listen(context.url, context.desk, token);
  }
  return stream;
}

/** Checks of streams of changes, which run only on services that have them. */
export const EVENTS: Readonly<Record<string, Check>> = {
  "tells a user's desks of their changes, and of no one else's": async (context) => {
    const stream = await opened(context, context.token);
    try {
      equal(stream.status, 200);
      const theirs = path(context.desk, 'user', 'settings', 'k');
      await create(context, theirs, document(1), context.otherToken);
      await create(context, path(context.desk, 'user', 'state', 'k'));
      const change = await stream.next(SOON);
      ok(isDocumentChanged(change), `${JSON.stringify(change)} is no change`);
      deepEqual({ scope: change.scope, kind: change.kind }, { scope: 'user', kind: 'state' });
    } finally {
      stream.close();
    }
  },

  'lets a user have only so many streams of changes': async (context) => {
    const streams: Stream[] = [];
    try {
      for (let n = 0; n < Limit.streamsPerUser; n += 1) {
        streams.push(await opened(context, context.token));
      }
      ok(
        streams.every(({ status }) => status === 200),
        'a stream did not open',
      );
      streams.push(await listen(context.url, context.desk, context.token));
      equal(streams.at(-1)?.status, 429);
      streams.push(await opened(context, context.otherToken));
      equal(streams.at(-1)?.status, 200, "one user's streams keep another from opening one");
    } finally {
      for (const stream of streams) {
        stream.close();
      }
    }
  },
};
