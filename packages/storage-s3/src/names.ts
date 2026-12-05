import { decode, encode } from './base32';

/** How long a part of an object's name may be: MinIO takes at most 255 bytes between slashes. */
const PART = 250;
/** How long a prefix may be, so that the longest name fits in the 1024 bytes that S3 takes. */
export const PREFIX_BYTES = 64;

/**
 * `text` in base32hex, in parts of at most `PART` characters, ended with `-`. Names sort as their
 * texts do, as `-` sorts before `/`, and `/` before every digit. As no part has `-`, no object's
 * name is the folder of another, which MinIO refuses.
 */
function named(text: string): string {
  const encoded = encode(text);
  const parts: string[] = [];
  for (let at = 0; at < encoded.length; at += PART) {
    parts.push(encoded.slice(at, at + PART));
  }
  return `${parts.join('/')}-`;
}

/** The text that `named` gave `name`. */
const unnamed = (name: string) => decode(name.slice(0, -1).replaceAll('/', ''));

/** The name of the object of `key` in `namespace`, or the start of the names of its objects. */
export const objectName = (prefix: string, namespace: string, key?: string) =>
  `${prefix}d/${named(namespace)}/${key === undefined ? '' : named(key)}`;

/** The namespace and key that `objectName` gave `name`. */
export function locationOf(prefix: string, name: string) {
  const rest = name.slice(`${prefix}d/`.length);
  // The namespace ends at its first `-`, as no part has one.
  const end = rest.indexOf('-/') + 1;
  return { namespace: unnamed(rest.slice(0, end)), key: unnamed(rest.slice(end + 1)) };
}
