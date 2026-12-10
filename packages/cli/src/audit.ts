// `qordia audit verify`: checks the hash chains of the runtime's audit files. Each line is
// `{"hash":"<sha256>",` and then its body, `"prev":"<sha256>","seq":<n>,` and the rest of the
// record. `hash` is the SHA-256 of the body's bytes, and `prev` the hash of the line before in the
// same run, or 64 zeros for the run's first (docs/adr/0013-audit-and-telemetry.md).
import { createHash } from 'node:crypto';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, join } from 'node:path';

/** What the first record of a run follows. */
const FIRST = '0'.repeat(64);
/** The start of a line: its hash, then its body, which starts with `prev` and `seq`. */
const START = /^\{"hash":"([0-9a-f]{64})",(?="prev":"([0-9a-f]{64})","seq":(\d+),)/;
/** The findings kept for one file, which bounds what a damaged folder costs. */
const MOST_FINDINGS = 100;
/** A run's files: `<start>-<pid>-<seq>.ndjson`, where `seq` is that of its first record. */
const FILE = /^(.+)-(\d+)\.ndjson$/;

/** Something wrong with a line of an audit file. */
export interface Finding {
  /** The file. */
  file: string;
  /** The line, from 1. */
  line: number;
  /** What is wrong. */
  problem: string;
  /**
   * Whether the chain is broken there, as when a line was changed, removed, added or moved. If not,
   * records were lost without tampering, as when the runtime stopped while writing a line.
   */
  broken: boolean;
}

/** What `verifyAudit` found. */
export interface Verified {
  /** The runs of the runtime the files hold. */
  runs: number;
  /** The lines that are whole records. */
  records: number;
  findings: Finding[];
}

/** The folder where the runtime keeps its audit files on this computer. */
export function auditFolder(): string {
  const identifier = 'dev.qordia.desktop';
  const home = homedir();
  if (process.platform === 'win32') {
    const local = process.env['LOCALAPPDATA'] ?? join(home, 'AppData', 'Local');
    return join(local, identifier, 'audit');
  }
  if (process.platform === 'darwin') {
    return join(home, 'Library', 'Application Support', identifier, 'audit');
  }
  const data = process.env['XDG_DATA_HOME'] ?? join(home, '.local', 'share');
  return join(data, identifier, 'audit');
}

/** Checks the audit files at `paths`, each a file or a folder of them. */
export function verifyAudit(paths: readonly string[]): Verified {
  const runs = new Map<string, Part[]>();
  for (const file of paths.flatMap(files)) {
    const match = FILE.exec(basename(file));
    const run = match?.[1] ?? file;
    const parts = runs.get(run) ?? [];
    parts.push({ file, seq: Number(match?.[2] ?? 0) });
    runs.set(run, parts);
  }
  const verified: Verified = { runs: runs.size, records: 0, findings: [] };
  for (const parts of runs.values()) {
    parts.sort((a, b) => a.seq - b.seq);
    verifyRun(parts, verified);
  }
  return verified;
}

function files(path: string): string[] {
  if (!statSync(path).isDirectory()) {
    return [path];
  }
  const names = readdirSync(path).filter((name) => name.endsWith('.ndjson'));
  return names.sort().map((name) => join(path, name));
}

/** A file of a run, and the `seq` of its first record, as its name says. */
interface Part {
  file: string;
  seq: number;
}

/** The hash and place of the last line checked. */
interface Link {
  hash: string;
  seq: number;
}

/** Checks the files of one run, in order, adding to `verified`. */
function verifyRun(parts: readonly Part[], verified: Verified): void {
  // Before the run's first line, what its file's name says comes first.
  let last: Link | number = parts[0]?.seq ?? 0;
  for (const { file } of parts) {
    last = verifyFile(file, last, verified);
  }
}

/** Checks the lines of `file`, which come after `last`, and returns its last record's link. */
function verifyFile(file: string, after: Link | number, verified: Verified): Link | number {
  const lines = readFileSync(file).toString('utf8').split('\n');
  // A whole file ends with a line break, after which there is nothing.
  const cut = lines.pop() ?? '';
  let [last, found] = [after, 0];
  for (const [i, text] of lines.entries()) {
    if (found === MOST_FINDINGS) {
      const problem = 'it and the lines after it were not checked, after too many problems';
      verified.findings.push({ file, line: i + 1, problem, broken: true });
      return last;
    }
    const checked = checkLine(text, last);
    if ('problem' in checked) {
      verified.findings.push({ file, line: i + 1, ...checked });
      found += 1;
    }
    if ('link' in checked) {
      verified.records += 1;
      last = checked.link;
    }
  }
  if (cut !== '') {
    const problem = 'it is cut short: the runtime stopped while writing it';
    verified.findings.push({ file, line: lines.length + 1, problem, broken: false });
  }
  return last;
}

type Checked = { link: Link } | { problem: string; broken: boolean; link?: Link };

/** Checks one line, which comes after `last`, or starts the run at the `seq` it is. */
function checkLine(text: string, last: Link | number): Checked {
  if (text.includes('\r')) {
    return { problem: 'it has a carriage return: the file was saved as text', broken: true };
  }
  const [start, hash = '', prev = '', digits = ''] = START.exec(text) ?? [];
  const seq = Number(digits);
  if (start === undefined || !Number.isSafeInteger(seq)) {
    return { problem: 'it does not start with its hash, prev and seq', broken: true };
  }
  const link = { hash, seq };
  const body = text.slice(start.length);
  if (createHash('sha256').update(body, 'utf8').digest('hex') !== hash) {
    return { problem: 'its hash does not match it: the line was changed', broken: true, link };
  }
  const problem = follows({ prev, seq }, last);
  return problem === undefined ? { link } : { ...problem, link };
}

/** What is wrong with where `record` stands after `last`, if anything. */
function follows(
  record: { prev: string; seq: number },
  last: Link | number,
): { problem: string; broken: boolean } | undefined {
  if (typeof last === 'number') {
    if (record.seq !== last) {
      return { problem: 'lines were removed from the start of the file', broken: true };
    }
    if (record.seq === 0 && record.prev !== FIRST) {
      return { problem: 'the first record of the run follows another', broken: true };
    }
    // The runtime removes a run's oldest files once its folder grows too large.
    if (record.seq > 0) {
      const problem = `the run's records before seq ${String(record.seq)} are not here`;
      return { problem, broken: false };
    }
    return undefined;
  }
  if (record.prev !== last.hash || record.seq !== last.seq + 1) {
    const problem = 'it does not follow the line before: a line was removed, added or moved';
    return { problem, broken: true };
  }
  return undefined;
}
