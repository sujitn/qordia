// What a request must be, as the Rust service has it: keys and desks of `qordia-workspace`, and the
// limits of `qordia_core::Limit`.
import type { IncomingMessage } from 'node:http';

import type { StateDocument } from '@qordia/protocol';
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

const noDocument = (why: string) =>
  new Refusal(400, 'invalid_input', `the body is no document: ${why}`);

/** An integer as serde reads an `i64`: no fraction, no exponent and no `-0`. */
const INTEGER = /^(0|-?[1-9][0-9]{0,18})$/;

/** Where the string that starts at `start` of the JSON `text` ends, at its closing quote. */
function stringEnd(text: string, start: number): number {
  let end = start;
  // Each pass moves on to a later quote, of which there are fewer than characters.
  for (;;) {
    end = text.indexOf('"', end + 1);
    if (end < 0) return text.length;
    let slashes = 0;
    while (text.charCodeAt(end - 1 - slashes) === 92) slashes += 1;
    if (slashes % 2 === 0) return end;
  }
}

/**
 * What serde reads in JSON text that `JSON.parse` does not keep: whether the document or its
 * `revision` has a name twice, and how `revision.at` is written.
 */
class Names {
  twice = false;
  at = '';
  /** For each array or object open where the scan is: its names, if it is the document or its revision. */
  readonly #open: (Set<string> | null)[] = [];
  #name = '';
  readonly #colon = /\s*:\s*/y;
  readonly #number = /[^\s,}]*/y;

  constructor(text: string) {
    const structure = /["{}[\]]/g;
    // Each pass moves on to a later quote or bracket.
    for (let found = structure.exec(text); found && !this.twice; found = structure.exec(text)) {
      if (found[0] === '"') structure.lastIndex = this.#string(text, found.index);
      else this.#bracket(found[0]);
    }
  }

  #bracket(char: string) {
    if (char === '{') {
      const revision = this.#open[0] && this.#open.length === 1 && this.#name === 'revision';
      this.#open.push(this.#open.length === 0 || revision ? new Set() : null);
    } else if (char === '[') {
      this.#open.push(null);
    } else {
      this.#open.pop();
    }
  }

  /** Reads the string that starts at `start`, and returns where the scan goes on. */
  #string(text: string, start: number): number {
    const end = stringEnd(text, start);
    const names = this.#open.at(-1);
    this.#colon.lastIndex = end + 1;
    // Only a name has a colon after it.
    if (names && this.#colon.test(text)) {
      this.#name = JSON.parse(text.slice(start, end + 1)) as string;
      this.twice ||= names.has(this.#name);
      names.add(this.#name);
      if (this.#open.length === 2 && this.#name === 'at') {
        this.#number.lastIndex = this.#colon.lastIndex;
        this.at = this.#number.exec(text)?.[0] ?? '';
      }
    }
    return end + 1;
  }
}

/**
 * The document in `text`, if it is JSON that desks can read. They read it with serde, which refuses
 * a name twice in the document or its revision, and an `at` not written as an integer of 64 bits.
 */
function parse(text: string): StateDocument {
  const parsed: unknown = JSON.parse(text);
  const { twice, at } = new Names(text);
  if (twice) throw noDocument('it has a name twice');
  if (!isStateDocument(parsed)) throw noDocument('it needs `revision` and `value`');
  if (!INTEGER.test(at) || BigInt.asIntN(64, BigInt(at)) !== BigInt(at)) {
    throw noDocument('`revision.at` is no integer of 64 bits');
  }
  return parsed;
}

/** The document in the body of `request`, as its text, which the service keeps as it is. */
export async function documentOf(request: IncomingMessage): Promise<string> {
  const body = await bodyOf(request);
  let document: StateDocument;
  let text: string;
  try {
    text = UTF8.decode(body);
    document = parse(text);
  } catch (error) {
    throw error instanceof Refusal ? error : noDocument(String(error));
  }
  if (tooDeep(document)) {
    throw new Refusal(413, 'limit_exceeded', 'the value is too deep');
  }
  return text;
}

/** Refuses `value` if serde would: a number too large for a double, half of a character. */
function readable(value: unknown): void {
  if (typeof value === 'number' && !Number.isFinite(value)) {
    throw noDocument('a number is too large');
  }
  if (typeof value === 'string' && !value.isWellFormed()) {
    throw noDocument('it has half of a character');
  }
}

/** How many levels of arrays and objects serde reads in `value`. */
const READABLE_DEPTH = 126;

/**
 * Whether `value` of `document` has more than `Limit.valueDepth` levels of arrays and objects, as
 * Rust has it. First it refuses what serde would: what is not `readable`, names too, and a `value`
 * more than `READABLE_DEPTH` levels deep. serde skips other members, however deep.
 */
function tooDeep(document: object): boolean {
  let deep = false;
  // Each array or object, and its level in `value`: 1 for `value`, and 0 out of it.
  const rest: [object, number][] = [[document, 0]];
  const later = (inner: unknown, level: number) => {
    if (typeof inner !== 'object' || inner === null) {
      readable(inner);
    } else if (level > READABLE_DEPTH) {
      throw noDocument('it is too deep to read');
    } else {
      deep ||= level > Limit.valueDepth;
      rest.push([inner, level]);
    }
  };
  // Each pass takes one array or object, of which the document has fewer than its text has bytes.
  for (let next = rest.pop(); next !== undefined; next = rest.pop()) {
    const [part, level] = next;
    const below = level === 0 ? 0 : level + 1;
    if (Array.isArray(part)) {
      for (const item of part as unknown[]) later(item, below);
      continue;
    }
    for (const [name, inner] of Object.entries(part) as [string, unknown][]) {
      readable(name);
      later(inner, part === document && name === 'value' ? 1 : below);
    }
  }
  return deep;
}
