// `pnpm test:audit`: starts the real runtime and checks its audit file, as IT would. A desk that
// cannot start still says why, and a desk started again while it runs records nothing, as it
// hands over to the one that runs. Windows only for now. See docs/telemetry.md.
import { deepEqual, equal, ok } from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';

import { auditFiles, auditRecords } from '../runtime/audit.mjs';
import { RUNTIME, build, drive, forget, testApp, writeDesk } from '../runtime/launch.mjs';

const DIR = 'target/audit';

build();
mkdirSync(DIR, { recursive: true });
refused();
await startedAgain();
console.log('Audit: all checks passed.');

/** A desk whose manifest is not valid does not start, and its run of records says why. */
function refused() {
  const desk = `${DIR}/bad.json`;
  const app = { ...testApp('blotter'), type: 'native' };
  writeFileSync(desk, JSON.stringify({ platform: { id: 'audit-bad', name: 'Bad' }, apps: [app] }));
  const { status, pid } = start(desk);
  equal(status, 1, 'the desk does not start');
  const records = auditRecords(pid);
  deepEqual(
    records.map((record) => record.type),
    ['policy.applied', 'manifest.rejected'],
  );
  equal(records[1]?.code, 'invalid_input');
}

/** A desk started again while it runs hands over, and keeps no audit file of its own. */
async function startedAgain() {
  forget('audit-test');
  const manifest = {
    platform: { id: 'audit-test', name: 'Audit test' },
    apps: [testApp('blotter')],
  };
  const desk = writeDesk(DIR, manifest);
  await drive(desk, `${DIR}/runtime.log`, (_port, pid) => {
    const again = start(desk);
    equal(again.status, 0, 'it hands over');
    deepEqual(auditFiles(again.pid), [], 'a desk started again records nothing');
    const types = auditRecords(pid).map((record) => record.type);
    ok(types.includes('manifest.loaded'), String(types));
    return Promise.resolve();
  });
  forget('audit-test');
}

/**
 * Runs the runtime on `desk` until it exits, for at most 30 seconds.
 * @param {string} desk
 */
function start(desk) {
  return spawnSync(RUNTIME, ['--manifest', desk], { stdio: 'ignore', timeout: 30_000 });
}
