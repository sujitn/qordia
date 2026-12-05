import { equal, ok } from 'node:assert/strict';

import { isPlatformError, toSegment } from '@qordia/protocol/storage';

/** How long one request may take. */
const TIMEOUT = 30_000;
/** How many reads a stream of changes may take for one event. */
const PASSES = 10_000;

/** What a service answered. */
export interface Answer {
  readonly status: number;
  readonly headers: Headers;
  readonly text: string;
}

export interface Request {
  /** The access token, or `null` for none. */
  readonly token?: string | null;
  readonly headers?: Readonly<Record<string, string>>;
  readonly body?: string;
}

/** Calls the service at `url` with the `path` under it, such as `v1/capabilities`. */
export async function call(
  url: string,
  method: string,
  path: string,
  { token = null, headers = {}, body }: Request = {},
): Promise<Answer> {
  const authorization: Record<string, string> = token ? { authorization: `Bearer ${token}` } : {};
  const response = await fetch(`${url}/${path}`, {
    method,
    headers: { ...authorization, ...headers },
    ...(body === undefined ? {} : { body }),
    signal: AbortSignal.timeout(TIMEOUT),
  });
  return { status: response.status, headers: response.headers, text: await response.text() };
}

/** The path of the place `scope`/`kind` of `desk`, or of the document `key` in it. */
export function path(desk: string, scope: string, kind: string, key?: string): string {
  const document = key === undefined ? [] : [toSegment(key)];
  return ['v1', toSegment(desk), scope, kind, ...document].join('/');
}

/** Fails unless `answer` has `status`, and for a refusal, an error with `code`. */
export function expect(answer: Answer, status: number, code?: string): void {
  const said = answer.text.slice(0, 200);
  equal(
    answer.status,
    status,
    `the answer is ${String(answer.status)}, not ${String(status)}: ${said}`,
  );
  if (code !== undefined) {
    const error: unknown = JSON.parse(answer.text);
    ok(isPlatformError(error), `the answer is no error: ${said}`);
    equal(error.code, code);
  }
}

/** The ETag of `answer`, which every document has. */
export function etagOf(answer: Answer): string {
  const etag = answer.headers.get('etag');
  ok(etag !== null && /^"[!#-~]+"$/.test(etag), `${String(etag)} is no strong ETag`);
  return etag;
}

/** A stream of changes, as the service sends them. */
export interface Stream {
  readonly status: number;
  /** The next event's data, within `ms`, or `undefined` if none comes. */
  next(ms: number): Promise<unknown>;
  close(): void;
}

/** Opens the stream of changes to the documents of `desk`. */
export async function listen(url: string, desk: string, token: string): Promise<Stream> {
  const control = new AbortController();
  const opening = setTimeout(() => {
    control.abort();
  }, TIMEOUT);
  const response = await fetch(`${url}/v1/${toSegment(desk)}/events`, {
    headers: { authorization: `Bearer ${token}`, accept: 'text/event-stream' },
    signal: control.signal,
  }).finally(() => {
    clearTimeout(opening);
  });
  const reader = response.body?.pipeThrough(new TextDecoderStream()).getReader();
  let buffer = '';
  const next = async (ms: number) => {
    const timer = setTimeout(() => {
      control.abort();
    }, ms);
    try {
      // Each pass takes an event from what was read, or reads more. The timer ends the stream.
      for (let pass = 0; pass < PASSES; pass += 1) {
        const end = buffer.indexOf('\n\n');
        if (end >= 0) {
          const data = dataOf(buffer.slice(0, end));
          buffer = buffer.slice(end + 2);
          if (data !== undefined) return JSON.parse(data) as unknown;
          continue;
        }
        const read = await reader?.read();
        if (!read || read.done) return undefined;
        buffer += read.value;
      }
      return undefined;
    } catch {
      return undefined;
    } finally {
      clearTimeout(timer);
    }
  };
  return {
    status: response.status,
    next,
    close: () => {
      control.abort();
    },
  };
}

/** The data of an event of a stream, or `undefined` for a comment, which keeps it open. */
function dataOf(event: string): string | undefined {
  const data = event.split('\n').filter((line) => line.startsWith('data:'));
  return data.length === 0 ? undefined : data.map((line) => line.slice('data:'.length)).join('\n');
}
