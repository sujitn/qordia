// `pnpm test:diagnostics`: runs the real runtime with `--diagnostics <file>`, as IT or a script
// would, unpacks the zip it writes with Windows' own tar, and checks that what shows a problem is
// in it and that no secret is: not in the manifest, the policy, a log or the list of crashes. Its
// audit files are those of the folder, byte for byte, and `qordia audit verify` finds their chains
// whole. Windows only for now. See docs/telemetry.md.
import { deepEqual, equal, ok } from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

import { verifyAudit } from '../runtime/audit.mjs';
import { KEPT, RUNTIME, build, testApp, testPolicy } from '../runtime/launch.mjs';
import { scan } from '../state/scan.mjs';

const DIR = resolve('target/diagnostics');
/** Windows' own tar, which unpacks a zip as people's computers do. */
const TAR = join(process.env['SystemRoot'] ?? 'C:\\Windows', 'System32', 'tar.exe');
/** The name of a run that starts last of all, so that diagnostics take its files. */
const LAST = '99991231T000000000Z-1-0';
/** Each secret planted, which the zip must not hold. */
const SECRETS = ['LOGSECRET', 'TOKENSECRET', 'URLSECRET', 'SETTINGSECRET', 'POLICYSECRET'];

build();
rmSync(DIR, { recursive: true, force: true });
mkdirSync(DIR, { recursive: true });
const long = `LOGSECRET${'x'.repeat(40)}`;
const planted = [
  plant('logs', `${LAST}.log`, `INFO qordia: connected code=LOGSECRET1 ${long}\nINFO qordia: ok\n`),
  plant('audit', `${LAST}.ndjson`, sealedLine('{"type":"desk.opened"}')),
];
try {
  whole();
  notJson();
} finally {
  for (const file of planted) rmSync(file, { force: true });
}
console.log('Diagnostics: all checks passed.');

/** A desk's diagnostics hold what shows a problem, and none of its secrets. */
function whole() {
  const app = { ...testApp('blotter'), hostManifests: { x: { accessToken: 'TOKENSECRET' } } };
  const manifest = {
    platform: { id: 'diagnostics', name: 'Diagnostics' },
    apps: [app],
    state: { remote: { url: 'https://state.acme.example/v1?key=URLSECRET' } },
    modules: [{ package: '@acme/feed', settings: { apiKey: 'SETTINGSECRET' } }],
  };
  const out = collect('whole', JSON.stringify(manifest));
  const files = listed(out);
  for (const name of ['versions.json', 'policy.json', 'manifest.json', 'crashes.txt']) {
    ok(files.includes(name), `the zip holds ${name}`);
  }
  ok(!files.includes('problems.txt'), `nothing is missing: ${read(out, 'problems.txt')}`);
  ok(!files.some((name) => name.endsWith('.dmp')), 'the zip holds no crash dump');
  equal(
    read(out, `logs/${LAST}.log`),
    'INFO qordia: connected code=[redacted] [redacted]\nINFO qordia: ok\n',
  );
  ok(read(out, 'manifest.json').includes('"apiKey": "[redacted]"'));
  ok(read(out, 'manifest.json').includes('"https://state.acme.example/v1"'));
  ok(read(out, 'policy.json').includes('"https://crash.acme.example/api/1/minidump/"'));
  /** @type {unknown} */
  const parsed = JSON.parse(read(out, 'versions.json'));
  const versions = /** @type {Record<string, string | null>} */ (parsed);
  for (const known of ['runtime', 'webview', 'os', 'arch']) {
    ok(versions[known], `the zip says the ${known}'s version`);
  }
  sealed(out, files);
  console.log(`A desk's diagnostics: ${String(files.length)} files, and no secret.`);
}

/** A manifest that is not JSON is left out, and the zip says why. */
function notJson() {
  const out = collect('not-json', '{"modules": [{"settings": {"k": "SETTINGSECRET"}}');
  const files = listed(out);
  ok(!files.includes('manifest.json'), 'no manifest');
  const problems = read(out, 'problems.txt');
  ok(problems.includes('manifest.json: at modules: EOF while parsing'), problems);
  console.log('A manifest that is not JSON: left out, and said why.');
}

/**
 * Runs the runtime with `--diagnostics` for the manifest `text`, under a policy with a secret in a
 * URL, unpacks the zip, checks that no secret is in it, and returns where it is unpacked.
 * @param {string} name
 * @param {string} text
 */
function collect(name, text) {
  const desk = join(DIR, `${name}.json`);
  writeFileSync(desk, text);
  const crashReports = 'https://crash.acme.example/api/1/minidump/?sentry_key=POLICYSECRET';
  const policy = testPolicy(DIR, name, { CrashReportUrl: crashReports });
  const zip = join(DIR, `${name}.zip`);
  const ran = spawnSync(RUNTIME, ['--diagnostics', zip, '--manifest', desk], {
    env: { ...process.env, ...policy },
    encoding: 'utf8',
    timeout: 60_000,
  });
  equal(ran.status, 0, `the runtime wrote the zip: ${ran.stderr}`);
  ok(ran.stderr.includes(`Diagnostics are in ${zip}.`), ran.stderr);
  const out = join(DIR, name);
  mkdirSync(out);
  execFileSync(TAR, ['-xf', zip, '-C', out]);
  const found = scan([out], {});
  for (const secret of SECRETS) deepEqual(found.where(secret), [], `${secret} is in the zip`);
  return out;
}

/**
 * The audit files in the zip are those of the audit folder as they were, and verify.
 * @param {string} out
 * @param {string[]} files
 */
function sealed(out, files) {
  const audit = files.filter((name) => name.startsWith('audit/'));
  ok(audit.length > 0, 'the zip holds audit files');
  for (const name of audit) {
    const zipped = readFileSync(join(out, name));
    const kept = readFileSync(join(KEPT, name));
    ok(kept.subarray(0, zipped.length).equals(zipped), `${name} is as it was`);
  }
  verifyAudit([join(out, 'audit')]);
}

/**
 * Writes `text` to the file `name` in the runtime's `folder`, and says where.
 * @param {string} folder
 * @param {string} name
 * @param {string} text
 */
function plant(folder, name, text) {
  mkdirSync(join(KEPT, folder), { recursive: true });
  const file = join(KEPT, folder, name);
  writeFileSync(file, text);
  return file;
}

/**
 * The first line of a run's audit file, sealed as the runtime seals it, for the record `record`.
 * @param {string} record
 */
function sealedLine(record) {
  const body = `"prev":"${'0'.repeat(64)}","seq":0,${record.slice(1)}`;
  const hash = createHash('sha256').update(body, 'utf8').digest('hex');
  return `{"hash":"${hash}",${body}\n`;
}

/**
 * The files under `dir`, as paths with `/`.
 * @param {string} dir
 */
function listed(dir) {
  const entries = readdirSync(dir, { recursive: true, withFileTypes: true });
  const files = entries.filter((entry) => entry.isFile());
  return files.map((entry) =>
    join(entry.parentPath, entry.name)
      .slice(dir.length + 1)
      .replaceAll('\\', '/'),
  );
}

/**
 * The text of `name` in `out`, or nothing if there is none.
 * @param {string} out
 * @param {string} name
 */
function read(out, name) {
  try {
    return readFileSync(join(out, name), 'utf8');
  } catch {
    return '';
  }
}
