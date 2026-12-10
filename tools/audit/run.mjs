// `pnpm test:audit`: starts the real runtime and checks its audit file, as IT would, and the
// syslog server that machine policy (`AuditSinks`) sends the records to as well. A desk that
// cannot start still says why, to both, before it ends. A desk started again while it runs records
// nothing, and connects to nothing, as it hands over to the one that runs. Windows only for now.
// See docs/telemetry.md.
import { deepEqual, equal, ok } from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

import { auditFiles, auditRecords } from '../runtime/audit.mjs';
import { RUNTIME, build, drive, forget, testApp, writeDesk } from '../runtime/launch.mjs';
import { syslogServer } from './syslog.mjs';

const DIR = 'target/audit';

build();
mkdirSync(DIR, { recursive: true });
await refused();
await startedAgain();
console.log('Audit: all checks passed.');

/**
 * A desk whose manifest is not valid does not start, and its run of records says why, in its
 * audit file and to syslog, before it ends.
 */
async function refused() {
  const desk = `${DIR}/bad.json`;
  const app = { ...testApp('blotter'), type: 'native' };
  writeFileSync(desk, JSON.stringify({ platform: { id: 'audit-bad', name: 'Bad' }, apps: [app] }));
  const syslog = await syslogServer();
  const started = performance.now();
  const { status, pid } = await start(desk, policy('refused', syslog.port));
  const ended = performance.now() - started;
  equal(status, 1, 'the desk does not start');
  ok(ended < 5000, `a desk refused ends at once, not in ${ended.toFixed(0)} ms`);
  const records = auditRecords(pid);
  deepEqual(
    records.map((record) => record.type),
    ['policy.applied', 'manifest.rejected'],
  );
  equal(records[1]?.code, 'invalid_input');
  const sent = await syslog.received(records.length, 1000);
  deepEqual(sent, records, 'syslog has the records of the file, sent as it ended');
  syslog.close();
  console.log(
    `A desk refused: its records reached syslog, and it ended in ${ended.toFixed(0)} ms.`,
  );
}

/**
 * A desk started again while it runs hands over, and neither keeps an audit file of its own nor
 * connects to syslog. The desk that runs sends its records as it goes.
 */
async function startedAgain() {
  forget('audit-test');
  const manifest = {
    platform: { id: 'audit-test', name: 'Audit test' },
    apps: [testApp('blotter')],
  };
  const desk = writeDesk(DIR, manifest);
  const [running, again] = [await syslogServer(), await syslogServer()];
  const runs = { QORDIA_TEST_POLICY: policy('running', running.port) };
  await drive(
    desk,
    `${DIR}/runtime.log`,
    async (_port, pid) => {
      // Records go out once its run has begun, past the check for a desk that runs already.
      await running.received(1, 30_000);
      const second = await start(desk, policy('again', again.port));
      equal(second.status, 0, 'it hands over');
      deepEqual(auditFiles(second.pid), [], 'a desk started again records nothing');
      equal(again.connections(), 0, 'a desk started again connects to nothing');
      const records = auditRecords(pid);
      const types = records.map((record) => record.type);
      ok(types.includes('manifest.loaded'), String(types));
      const sent = await running.received(records.length, 5000);
      deepEqual(sent.slice(0, records.length), records, 'sent as it goes');
    },
    runs,
  );
  running.close();
  again.close();
  forget('audit-test');
}

/**
 * The file of a machine policy that sends audit records to syslog on `port`, named for `run`.
 * @param {string} run
 * @param {number} port
 */
function policy(run, port) {
  const file = resolve(DIR, `${run}-policy.json`);
  writeFileSync(file, JSON.stringify({ AuditSinks: [`syslog+tcp://127.0.0.1:${String(port)}`] }));
  return file;
}

/**
 * Runs the runtime on `desk`, with the machine policy in the file `policy`, until it exits, for
 * at most 30 seconds.
 * @param {string} desk
 * @param {string} policy
 */
async function start(desk, policy) {
  const child = spawn(RUNTIME, ['--manifest', desk], {
    env: { ...process.env, QORDIA_TEST_POLICY: policy },
    stdio: 'ignore',
    timeout: 30_000,
  });
  await once(child, 'exit');
  return { status: child.exitCode, pid: child.pid ?? 0 };
}
