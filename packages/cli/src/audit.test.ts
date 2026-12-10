import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join } from 'node:path';

import { afterAll, describe, expect, it } from 'vitest';

import { auditFolder, verifyAudit } from './audit';

/** A run of three records the runtime's own tests seal, byte for byte. */
const RUN = readFileSync(
  new URL('../../../crates/qordia-audit/tests/fixtures/chain/run.ndjson', import.meta.url),
  'utf8',
);
const LINES = RUN.split('\n').slice(0, -1);

const folder = mkdtempSync(join(tmpdir(), 'qordia-audit-'));
afterAll(() => {
  rmSync(folder, { recursive: true, force: true });
});

let written = 0;

/**
 * Writes each of `files` as one file of a new run, named as the runtime names it, by the `seq` of
 * its first line, and returns their paths.
 */
function run(...files: string[][]): string[] {
  written += 1;
  let seq = 0;
  return files.map((lines) => {
    const path = join(folder, `20261210T093000Z-${String(written)}-${String(seq)}.ndjson`);
    writeFileSync(path, lines.map((line) => `${line}\n`).join(''));
    seq += lines.length;
    return path;
  });
}

/** `line` with its body changed by `change`, and hashed again to match. */
function rehashed(line: string, change: (body: string) => string): string {
  const body = change(line.slice(line.indexOf(',') + 1));
  const hash = createHash('sha256').update(body, 'utf8').digest('hex');
  return `{"hash":"${hash}",${body}`;
}

function problems(paths: string[]): [number, string, boolean][] {
  return verifyAudit(paths).findings.map((f) => [f.line, f.problem, f.broken]);
}

describe('qordia audit verify, in a file', () => {
  it('finds a run the runtime sealed whole', () => {
    expect(LINES).toHaveLength(3);
    expect(verifyAudit(run(LINES))).toEqual({ runs: 1, records: 3, findings: [] });
  });

  it('finds a line that was changed', () => {
    const changed = LINES.map((line, i) => (i === 1 ? line.replace('Acme', 'Acne') : line));
    expect(problems(run(changed))).toEqual([
      [2, 'its hash does not match it: the line was changed', true],
    ]);
  });

  it('finds a line that was changed and hashed again where the next line no longer follows', () => {
    const changed = [...LINES];
    changed[1] = rehashed(LINES[1] ?? '', (body) => body.replace('Acme', 'Acne'));
    const problem = 'it does not follow the line before: a line was removed, added or moved';
    expect(problems(run(changed))).toEqual([[3, problem, true]]);
  });

  it('finds lines removed from the start of a run', () => {
    const problem = 'lines were removed from the start of the file';
    expect(problems(run(LINES.slice(1)))).toEqual([[1, problem, true]]);
  });

  it('finds a line that was removed, or lines that were moved', () => {
    const problem = 'it does not follow the line before: a line was removed, added or moved';
    const [first = '', second = '', third = ''] = LINES;
    expect(problems(run([first, third]))).toEqual([[2, problem, true]]);
    expect(problems(run([first, third, second]))).toEqual([
      [2, problem, true],
      [3, problem, true],
    ]);
  });

  it('keeps a hundred findings a file', () => {
    const findings = verifyAudit(run(Array<string>(150).fill('not a record'))).findings;
    expect(findings).toHaveLength(101);
    expect(findings.at(-1)).toEqual({
      file: expect.any(String) as string,
      line: 101,
      problem: 'it and the lines after it were not checked, after too many problems',
      broken: true,
    });
  });

  it('finds a file saved as text on Windows', () => {
    const problem = 'it has a carriage return: the file was saved as text';
    expect(problems(run(LINES.map((line) => `${line}\r`)))).toEqual([
      [1, problem, true],
      [2, problem, true],
      [3, problem, true],
    ]);
  });
});

describe('qordia audit verify, across files', () => {
  it('notes, but does not count as broken, a last line cut short', () => {
    const [path = ''] = run(LINES);
    writeFileSync(path, `${RUN}{"hash":"ab`);
    expect(problems([path])).toEqual([
      [4, 'it is cut short: the runtime stopped while writing it', false],
    ]);
  });

  it('follows a run across its files, in order, and notes its first files gone', () => {
    const [first = '', second = '', third = ''] = LINES;
    const paths = run([first], [second], [third]);
    expect(verifyAudit(paths)).toEqual({ runs: 1, records: 3, findings: [] });
    expect(verifyAudit([...paths].reverse()).findings).toEqual([]);
    expect(problems(paths.slice(1))).toEqual([
      [1, "the run's records before seq 1 are not here", false],
    ]);
    const problem = 'it does not follow the line before: a line was removed, added or moved';
    expect(problems([paths[0] ?? '', paths[2] ?? ''])).toEqual([[1, problem, true]]);
  });

  it('looks in the folder of the runtime the shell builds', () => {
    const config = new URL('../../../apps/shell/src-tauri/tauri.conf.json', import.meta.url);
    const { identifier } = JSON.parse(readFileSync(config, 'utf8')) as { identifier: string };
    expect(basename(dirname(auditFolder()))).toBe(identifier);
  });

  it('reads every run in a folder', () => {
    const inside = mkdtempSync(join(folder, 'runs-'));
    writeFileSync(join(inside, 'a-1-0.ndjson'), RUN);
    writeFileSync(join(inside, 'b-2-0.ndjson'), RUN);
    writeFileSync(join(inside, 'notes.txt'), 'not audit');
    expect(verifyAudit([inside])).toEqual({ runs: 2, records: 6, findings: [] });
  });
});
