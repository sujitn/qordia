#!/usr/bin/env node
// `qordia manifest keygen` and `qordia manifest sign`, which make the keys and signatures of
// signed desks. Only the public part of a key is ever printed.
import { parseArgs } from 'node:util';

import { signDesk, writeKey } from './sign';

const USAGE = `Usage:
  qordia manifest keygen <key.pem>
      Writes a new signing key to key.pem, which must not exist yet, and prints its public part:
      the line to add to the ManifestSigningKeys policy. Keep key.pem secret, out of any repository.
  qordia manifest sign --key <key.pem> --for <url> <qordia.json>
      Writes qordia.json.jws, the signature of qordia.json for a desk that loads from <url>: the
      folder it is in, ending in /, or its own URL. A desk on this computer is a file URL of its
      real path, such as file:///C:/Desks/trading/.`;

const args = parsed();
const [group, command, file, ...rest] = args?.positionals ?? [];
const key = args?.values.key;
const place = args?.values.for;

try {
  if (group !== 'manifest' || file === undefined || rest.length > 0) {
    usage();
  } else if (command === 'keygen' && key === undefined && place === undefined) {
    console.log(writeKey(file));
  } else if (command === 'sign' && key !== undefined && place !== undefined) {
    console.log(`Wrote ${signDesk(key, place, file)}`);
  } else {
    usage();
  }
} catch (error) {
  console.error(`qordia manifest ${String(command)}: ${(error as Error).message}`);
  process.exitCode = 1;
}

/** The arguments, or `undefined` for an option the commands do not have. */
function parsed() {
  try {
    const options = { key: { type: 'string' }, for: { type: 'string' } } as const;
    return parseArgs({ allowPositionals: true, options });
  } catch {
    return undefined;
  }
}

function usage(): void {
  console.error(USAGE);
  process.exitCode = 2;
}
