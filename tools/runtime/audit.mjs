// The audit files of one run of the runtime, in the audit folder every desk shares, checked by
// `qordia audit verify` as IT would check them. Windows only for now. See docs/telemetry.md.
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

import { KEPT } from './launch.mjs';

/** The runtime's audit folder. */
const AUDIT = join(KEPT, 'audit');
/** `qordia audit verify`, as `pnpm --filter @qordia/cli build` makes it. */
const CLI = 'packages/cli/dist/cli.js';
/** When this test began, as audit files name the start of their run. Process ids are reused. */
const SINCE = new Date().toISOString().replace(/[-:.]/g, '');

/**
 * The audit files of the run of the runtime, since this test began, that was process `pid`.
 * @param {number} pid
 */
export function auditFiles(pid) {
  if (!existsSync(AUDIT)) return [];
  const name = new RegExp(`^(\\d{8}T\\d{9}Z)-${String(pid)}-(\\d+)\\.ndjson$`);
  const runs = readdirSync(AUDIT).flatMap((file) => {
    const [, start = '', seq = ''] = name.exec(file) ?? [];
    return start >= SINCE ? [{ file: join(AUDIT, file), seq: Number(seq) }] : [];
  });
  return runs.sort((a, b) => a.seq - b.seq).map(({ file }) => file);
}

/**
 * Runs `qordia audit verify` on the audit files and folders `paths`: it throws if a chain is
 * broken.
 * @param {string[]} paths
 */
export function verifyAudit(paths) {
  execFileSync(process.execPath, [CLI, 'audit', 'verify', ...paths], { stdio: 'pipe' });
}

/**
 * @typedef {{ type: string, code?: string } & Record<string, unknown>} AuditRecord
 */

/**
 * The audit records of the run that was process `pid`, once `qordia audit verify` has found its
 * chain whole.
 * @param {number} pid
 * @returns {AuditRecord[]}
 */
export function auditRecords(pid) {
  const files = auditFiles(pid);
  if (files.length === 0)
    throw new Error(`the runtime, process ${String(pid)}, kept no audit file`);
  verifyAudit(files);
  const lines = files.flatMap((file) => readFileSync(file, 'utf8').split('\n'));
  const records = lines.filter((line) => line !== '');
  return records.map((line) => {
    /** @type {unknown} */
    const record = JSON.parse(line);
    return /** @type {AuditRecord} */ (record);
  });
}
