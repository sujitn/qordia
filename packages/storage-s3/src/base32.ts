// Base32 with the extended hex alphabet (RFC 4648, section 7), without padding. Its text sorts as
// the bytes it encodes do.

const ALPHABET = '0123456789ABCDEFGHIJKLMNOPQRSTUV';

/** `text` as base32hex of its UTF-8. */
export function encode(text: string): string {
  let out = '';
  let value = 0;
  let bits = 0;
  for (const byte of Buffer.from(text)) {
    value = (value << 8) | byte;
    bits += 8;
    // At most two characters for each byte.
    for (; bits >= 5; bits -= 5) {
      out += ALPHABET.charAt((value >>> (bits - 5)) & 31);
    }
    value &= (1 << bits) - 1;
  }
  return bits > 0 ? out + ALPHABET.charAt((value << (5 - bits)) & 31) : out;
}

/** The text that `encode` made `encoded` from. */
export function decode(encoded: string): string {
  const bytes: number[] = [];
  let value = 0;
  let bits = 0;
  for (const char of encoded) {
    const digit = ALPHABET.indexOf(char);
    if (digit < 0) throw new Error(`${encoded} is not base32hex`);
    value = (value << 5) | digit;
    bits += 5;
    if (bits >= 8) {
      bits -= 8;
      bytes.push((value >>> bits) & 255);
      value &= (1 << bits) - 1;
    }
  }
  return Buffer.from(bytes).toString();
}
