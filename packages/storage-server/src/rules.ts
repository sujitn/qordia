// What a request must be, as the Rust service has it: keys and desks of `qordia-workspace`, and the
// limits of `qordia_core::Limit`.
import type { IncomingMessage } from 'node:http';

import {
  Limit,
  fromSegment,
  isDocumentKind,
  isDocumentScope,
  isStateDocument,
} from '@qordia/protocol/storage';
import { namespace } from '@qordia/storage-provider-kit';

import type { Who } from './access';
import { Refusal, malformed } from './refusal';

// It keeps a byte order mark, which JSON then refuses, as Rust does.
const UTF8 = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });

/** The desk in `segment`: 1 to `Limit.deskLength` visible ASCII characters. */
export function deskOf(segment = ''): string {
  const desk = fromSegment(segment);
  if (desk === undefined) throw malformed('the desk is not base64url');
  if (!/^[!-~]+$/.test(desk) || desk.length > Limit.deskLength) {
    throw malformed('the desk is no platform id');
  }
  return desk;
}

/**
 * The key in `text`, which is `what` of the URL: 1 to `Limit.keyBytes` bytes of UTF-8, without
 * control characters, white space at either end, or the names `.` and `..`.
 */
export function keyOf(what: string, text = ''): string {
  const key = fromSegment(text);
  if (key === undefined) throw malformed(`${what} is not base64url`);
  const edges = /^\p{White_Space}|\p{White_Space}$/u.test(key);
  if (key === '' || edges || /\p{Cc}/u.test(key) || key === '.' || key === '..') {
    throw malformed(`${what} is no document key`);
  }
  if (Buffer.byteLength(key) > Limit.keyBytes) throw malformed(`${what} is too long`);
  return key;
}

/** A place of `who`, and where its documents are. */
export function placeOf(who: Who, desk: string, scope: unknown, kind: unknown) {
  if (!isDocumentScope(scope) || !isDocumentKind(kind)) {
    throw new Refusal(400, 'invalid_input', 'there is no such place');
  }
  return { namespace: namespace(desk, scope === 'team' ? null : who.user, kind), scope, kind };
}

/** The ETag of the document that a request changes, from `If-Match`. */
export function ifMatch(request: IncomingMessage): string {
  const etag = request.headers['if-match'];
  if (etag === undefined) {
    const why =
      'the request needs an `If-Match` with an ETag, or `If-None-Match: *` for a new document';
    throw new Refusal(428, 'invalid_input', why);
  }
  return etag.replace(/^"+|"+$/g, '');
}

/** The ETag a write expects at its key: `null` for none, with `If-None-Match: *`. */
export function expected(request: IncomingMessage): string | null {
  return request.headers['if-none-match'] === '*' ? null : ifMatch(request);
}

const tooLong = () => new Refusal(413, 'limit_exceeded', 'the body is too long');

/**
 * The body of `request`, if it is not too long. The rest of a long one is read and dropped, so the
 * client hears why rather than having its connection cut.
 */
function bodyOf(request: IncomingMessage): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    if (Number(request.headers['content-length'] ?? 0) > Limit.bodyBytes) {
      request.resume();
      reject(tooLong());
      return;
    }
    const chunks: Buffer[] = [];
    let length = 0;
    const read = (chunk: Buffer) => {
      length += chunk.length;
      if (length <= Limit.bodyBytes) {
        chunks.push(chunk);
        return;
      }
      request.off('data', read);
      request.resume();
      reject(tooLong());
    };
    request.on('data', read);
    request.once('end', () => {
      resolve(Buffer.concat(chunks));
    });
    request.once('error', reject);
  });
}

/** The document in the body of `request`, as its text, which the service keeps as it is. */
export async function documentOf(request: IncomingMessage): Promise<string> {
  const body = await bodyOf(request);
  let parsed: unknown;
  let text: string;
  try {
    text = UTF8.decode(body);
    parsed = JSON.parse(text);
  } catch (error) {
    throw new Refusal(400, 'invalid_input', `the body is no document: ${String(error)}`);
  }
  if (!isStateDocument(parsed)) {
    throw new Refusal(
      400,
      'invalid_input',
      'the body is no document: it needs `revision` and `value`',
    );
  }
  if (tooDeep(parsed.value)) {
    throw new Refusal(413, 'limit_exceeded', 'the value is too deep');
  }
  return text;
}

/** Whether `value` has more than `Limit.valueDepth` levels of arrays and objects. */
function tooDeep(value: unknown): boolean {
  const rest: [unknown, number][] = [[value, 1]];
  // Each pass takes one array or object, of which the value has fewer than its text has bytes.
  for (let next = rest.pop(); next !== undefined; next = rest.pop()) {
    const [part, level] = next;
    if (typeof part !== 'object' || part === null) continue;
    if (level > Limit.valueDepth) return true;
    for (const inner of Object.values(part)) {
      if (typeof inner === 'object' && inner !== null) rest.push([inner, level + 1]);
    }
  }
  return false;
}
