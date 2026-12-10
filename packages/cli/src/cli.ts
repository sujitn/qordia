#!/usr/bin/env node
// `qordia manifest keygen` and `qordia manifest sign`, which make the keys and signatures of
// signed desks, and `qordia audit verify`, which checks the runtime's audit files. Only the
// public part of a key is ever printed.
import { parseArgs } from 'node:util';

import { auditFolder, verifyAudit } from './audit';
import { signDesk, writeKey } from './sign';

const USAGE = `Usage:
  qordia manifest keygen <key.pem>
      Writes a new signing key to key.pem, which must not exist yet, and prints its public part:
      the line to add to the ManifestSigningKeys policy. Keep key.pem secret, out of any repository.
  qordia manifest sign --key <key.pem> --for <url> <qordia.json>
      Writes qordia.json.jws, the signature of qordia.json for a desk that loads from <url>: the
      folder it is in, ending in /, or its own URL. A desk on this computer is a file URL of its
      real path, such as file:///C:/Desks/trading/.
  qordia audit verify [<file or folder>...]
      Checks that the runtime's audit files are whole: that no line was changed, removed, added
      or moved. By default, the files in this computer's audit folder. Exits with 1 if not.`;

const args = parsed();
const [group, command, ...operands] = args?.positionals ?? [];
const [file] = operands;
const key = args?.values.key;
const place = args?.values.for;
const signing = key !== undefined || place !== undefined;

try {
  if (group === 'audit' && command === 'verify' && !signing) {
    verify(operands.length > 0 ? operands : [auditFolder()]);
  } else if (group !== 'manifest' || file === undefined || operands.length > 1) {
    usage();
  } else if (command === 'keygen' && !signing) {
    console.log(writeKey(file));
  } else if (command === 'sign' && key !== undefined && place !== undefined) {
    console.log(`Wrote ${signDesk(key, place, file)}`);
  } else {
    usage();
  }
} catch (error) {
  console.error(`qordia ${String(group)} ${String(command)}: ${(error as Error).message}`);
  process.exitCode = 1;
}

/** Prints what `qordia audit verify` finds in `paths`. */
function verify(paths: string[]): void {
  const { runs, records, findings } = verifyAudit(paths);
  for (const { file, line, problem, broken } of findings) {
    console.log(`${broken ? 'Broken' : 'Note'}: ${file}:${String(line)}: ${problem}`);
  }
  const broken = findings.some((finding) => finding.broken);
  const whole = broken ? 'a chain is broken' : 'every chain is whole';
  console.log(`${String(records)} records in ${String(runs)} runs: ${whole}.`);
  process.exitCode = broken ? 1 : 0;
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
