// `pnpm test:telemetry`: starts the real runtime with machine policy that sends telemetry, and
// checks that a broadcast from the blotter to the chart is one trace across both apps in Jaeger;
// that each `TelemetryMode` sends what it says, and with telemetry off by policy nothing reaches
// the collector; and that nothing sent holds a context, the user's name or the computer's.
// Windows only for now. See docs/telemetry.md.
import { deepEqual, equal, ok } from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { mkdirSync } from 'node:fs';
import { createServer } from 'node:http';
import { hostname, userInfo } from 'node:os';
import { setTimeout as sleep } from 'node:timers/promises';

import { evaluate, openApp, poll } from '../runtime/devtools.mjs';
import {
  build,
  drive,
  forget,
  listen,
  testApp,
  testPolicy,
  writeDesk,
} from '../runtime/launch.mjs';
import { jaeger } from './jaeger.mjs';

const DIR = 'target/telemetry';
const ID = 'telemetry-test';
const CHANNEL = 'fdc3.channel.1';

build();
forget(ID);
mkdirSync(DIR, { recursive: true });
const manifest = {
  platform: { id: ID, name: 'Telemetry test', startWorkspace: 'both' },
  apps: [testApp('blotter'), testApp('chart')],
  workspaces: [{ id: 'both', title: 'Both', apps: [{ appId: 'blotter' }, { appId: 'chart' }] }],
};
const desk = writeDesk(DIR, manifest);
await oneTrace();
await modes();
console.log('Telemetry: all checks passed.');

/**
 * A broadcast from the blotter to the chart is one trace in Jaeger, under the `traceId` the
 * blotter gave it: the blotter's span of the broadcast, and the chart's of the context, which
 * follows from it. Neither holds the context. The chart's launch has a span too.
 */
async function oneTrace() {
  const store = await jaeger(`${DIR}/jaeger`);
  try {
    const traceId = randomUUID();
    const ticker = `MARKER-${randomUUID()}`;
    const run = policy('full', 'full', store.endpoint);
    const both = (/** @type {{ service: string }[]} */ spans) =>
      ['blotter', 'chart'].every((app) => spans.some((span) => span.service === app));
    const [spans, launch] = await drive(
      desk,
      `${DIR}/runtime.log`,
      async (port) => {
        await broadcast(port, ticker, traceId);
        // While the desk runs, as the test ends it as a power cut would.
        const trace = await store.spans(traceId.replaceAll('-', ''), both);
        return [trace, await store.first('chart', 'app.launch')];
      },
      run,
    );
    const sent = spans.find((span) => span.name === 'broadcastRequest');
    const got = spans.find((span) => span.name === 'broadcastEvent');
    deepEqual([sent?.service, got?.service], ['blotter', 'chart']);
    equal(got?.parentSpanId, sent?.spanId, "the chart's span follows from the blotter's");
    ok(!JSON.stringify(spans).includes(ticker), 'no span holds the context');
    console.log(`One trace in Jaeger: ${spans.map((s) => `${s.service} ${s.name}`).join(', ')}.`);
    const took = Number(BigInt(launch.endTimeUnixNano) - BigInt(launch.startTimeUnixNano)) / 1e6;
    ok(took > 0, 'the launch lasts until the page joins the agent');
    console.log(`The chart's app.launch took ${String(took)} ms.`);
  } finally {
    store.close();
    forget(ID);
  }
}

/**
 * Each `TelemetryMode` sends what it says to the collector: `full` spans and the heartbeat,
 * `heartbeat` the heartbeat alone, and `off` nothing at all.
 */
async function modes() {
  const collector = await collecting();
  const sent = (/** @type {string} */ path) => () =>
    Promise.resolve(collector.paths().includes(path) || undefined);
  try {
    await withMode(collector, 'full', () => poll(sent('/v1/traces'), 10_000, 'no span'));
    ok(collector.paths().includes('/v1/metrics'), 'full sends the heartbeat');
    // Each waits longer than a span takes to arrive with telemetry full.
    await withMode(collector, 'heartbeat', async () => {
      await poll(sent('/v1/metrics'), 10_000, 'no heartbeat');
      await sleep(3000);
    });
    deepEqual(new Set(collector.paths()), new Set(['/v1/metrics']), 'a heartbeat alone');
    await withMode(collector, 'off', () => sleep(3000));
    deepEqual([collector.connections(), collector.paths()], [0, []], 'nothing is sent');
  } finally {
    collector.close();
  }
}

/**
 * Runs the desk with `mode` telemetry sent to `collector`, which keeps afresh: the blotter
 * broadcasts, then `after` runs. Nothing the collector gets holds the context, the user's name
 * or the computer's.
 * @param {Awaited<ReturnType<typeof collecting>>} collector
 * @param {string} mode
 * @param {() => Promise<unknown>} after
 */
async function withMode(collector, mode, after) {
  collector.reset();
  const ticker = `MARKER-${randomUUID()}`;
  const run = policy(`mode-${mode}`, mode, collector.endpoint);
  const test = async (/** @type {number} */ port) => {
    await broadcast(port, ticker, randomUUID());
    await after();
  };
  await drive(desk, `${DIR}/runtime-${mode}.log`, test, run);
  forget(ID);
  const sent = collector.bodies().toString('latin1').toLowerCase();
  for (const secret of [ticker, userInfo().username, hostname()]) {
    ok(!sent.includes(secret.toLowerCase()), `${mode} sends no ${secret}`);
  }
  const paths = [...new Set(collector.paths())].join(', ') || 'nothing';
  console.log(`${mode}: ${String(collector.connections())} connection(s), to ${paths}.`);
}

/**
 * Has the chart listen on the user channel, and the blotter broadcast an instrument of `ticker`
 * there, with the FDC3 `traceId`.
 * @param {number} port
 * @param {string} ticker
 * @param {string} traceId
 */
async function broadcast(port, ticker, traceId) {
  const [blotter, chart] = [await openApp(port, 'app-blotter'), await openApp(port, 'app-chart')];
  for (const page of [blotter, chart]) {
    await evaluate(page, `fdc3.joinUserChannel('${CHANNEL}')`);
  }
  const heard = `window.heard = new Promise((hear) => fdc3.addContextListener('fdc3.instrument', hear))`;
  await evaluate(chart, `(${heard}, true)`);
  const instrument = JSON.stringify({ type: 'fdc3.instrument', id: { ticker } });
  await evaluate(blotter, `fdc3.broadcast(${instrument}, { traceId: '${traceId}' })`);
  const got = /** @type {{ id: { ticker: string } }} */ (await evaluate(chart, 'window.heard'));
  equal(got.id.ticker, ticker, 'the chart got the broadcast');
}

/**
 * The machine policy of the run `run`, which sends `mode` telemetry to `endpoint`.
 * @param {string} run
 * @param {string} mode
 * @param {string} endpoint
 */
function policy(run, mode, endpoint) {
  return testPolicy(DIR, run, { TelemetryMode: mode, TelemetryEndpoint: endpoint });
}

/** A collector that takes anything, and keeps the path and body of each request. */
async function collecting() {
  let connections = 0;
  /** @type {string[]} */
  let paths = [];
  /** @type {Buffer[]} */
  let bodies = [];
  const server = createServer((request, response) => {
    paths.push(request.url ?? '');
    request.on('data', (/** @type {Buffer} */ chunk) => bodies.push(chunk));
    request.on('end', () => response.end());
  });
  server.on('connection', () => {
    connections += 1;
  });
  const port = await listen(server);
  return {
    endpoint: `http://127.0.0.1:${String(port)}/`,
    connections: () => connections,
    paths: () => paths,
    bodies: () => Buffer.concat(bodies),
    reset: () => {
      [connections, paths, bodies] = [0, [], []];
    },
    close: () => server.close(),
  };
}
