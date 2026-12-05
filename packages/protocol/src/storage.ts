/**
 * The limits of the Storage Protocol (`schemas/state-api.yaml`), checks for what crosses it,
 * generated from `qordia_core::Limit` and `schemas/`, and its segments of URLs, for storage
 * services, their clients and their tests.
 *
 * @packageDocumentation
 */
export * from './generated/checks';
export { Limit } from './generated/limits';

// It keeps a byte order mark, which a key can start with.
const UTF8 = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });

/** `text` as a segment of a URL: base64url of its UTF-8, without padding. */
export function toSegment(text: string): string {
  const bytes = new TextEncoder().encode(text);
  const binary = Array.from(bytes, (byte) => String.fromCharCode(byte)).join('');
  return btoa(binary).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
}

/** The text in a segment of a URL, or `undefined` unless the segment is its one spelling. */
export function fromSegment(segment: string): string | undefined {
  if (!/^[\w-]*$/.test(segment)) {
    return undefined;
  }
  try {
    const binary = atob(segment.replaceAll('-', '+').replaceAll('_', '/'));
    const text = UTF8.decode(Uint8Array.from(binary, (char) => char.charCodeAt(0)));
    return toSegment(text) === segment ? text : undefined;
  } catch {
    return undefined;
  }
}
