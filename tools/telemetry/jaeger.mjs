// Jaeger, the trace store `pnpm test:telemetry` reads the runtime's traces back from: the
// release's Windows build, downloaded once into `target/` and checked against the SHA-256 the
// release publishes for it, with its traces in memory.
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createReadStream, existsSync, mkdirSync, openSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

import { poll } from '../runtime/devtools.mjs';
import { freePort, powershell, started } from '../runtime/launch.mjs';

const NAME = 'jaeger-2.23.0-windows-amd64';
const ZIP = `https://github.com/jaegertracing/jaeger/releases/download/v2.23.0/${NAME}.zip`;
/** The SHA-256 of `jaeger.exe`, as `jaeger-2.23.0-windows-amd64.sha256sum.txt` has it. */
const SHA256 = 'be0b2dab260d7722f6e772b7a3cb94c34c8c1d21abe6bb0476ada997478743a8';

/**
 * @typedef {{ key: string, value: { stringValue?: string } }} Attribute
 * @typedef {{ traceId: string, spanId: string, parentSpanId?: string, name: string,
 *   startTimeUnixNano: string, endTimeUnixNano: string, attributes?: Attribute[] }} StoredSpan
 * @typedef {{ resource: { attributes: Attribute[] }, scopeSpans: { spans: StoredSpan[] }[] }}
 *   ResourceSpans
 * @typedef {StoredSpan & { service: string }} Found
 */

/**
 * Starts Jaeger, with its files in `dir`, and returns the base URL its OTLP/HTTP receiver takes
 * traces at, ways to read spans once they are there, and a way to stop it.
 * @param {string} dir
 */
export async function jaeger(dir) {
  const exe = await download(dir);
  const [otlp, query, grpc] = [await freePort(), await freePort(), await freePort()];
  const config = resolve(dir, 'config.yaml');
  writeFileSync(config, configuration(otlp, query, grpc));
  const log = resolve(dir, 'jaeger.log');
  const out = openSync(log, 'w');
  const child = spawn(exe, ['--config', config], { stdio: ['ignore', out, out] });
  const api = `http://127.0.0.1:${String(query)}/api/v3`;
  const up = () =>
    fetch(`${api}/services`).then(
      (answer) => answer.ok || undefined,
      () => undefined,
    );
  await started(
    child,
    'Jaeger',
    () => poll(up, 30_000, 'Jaeger did not start'),
    () => log,
  );
  return {
    endpoint: `http://127.0.0.1:${String(otlp)}/`,
    /**
     * The spans of the trace `id`, in hex, once `enough` says they are all there.
     * @param {string} id
     * @param {(spans: Found[]) => boolean} enough
     */
    spans: (id, enough) => {
      const found = async () => {
        const spans = await trace(`${api}/traces/${id}`);
        return enough(spans) ? spans : undefined;
      };
      return poll(found, 30_000, `Jaeger had not all of trace ${id}`);
    },
    /**
     * The first span named `name` of `service` within an hour of now, once there is one.
     * @param {string} service
     * @param {string} name
     */
    first: (service, name) => {
      const query = new URLSearchParams({
        'query.service_name': service,
        'query.operation_name': name,
        'query.start_time_min': new Date(Date.now() - 3_600_000).toISOString(),
        'query.start_time_max': new Date(Date.now() + 3_600_000).toISOString(),
      });
      const found = async () => {
        const spans = await trace(`${api}/traces?${query.toString()}`);
        return spans.find((span) => span.name === name);
      };
      return poll(found, 30_000, `Jaeger had no ${name} of ${service}`);
    },
    close: () => child.kill(),
  };
}

/**
 * The spans of the trace at `url`, each with its service. None while it has none.
 * @param {string} url
 * @returns {Promise<Found[]>}
 */
async function trace(url) {
  const answer = await fetch(url);
  if (!answer.ok) {
    return [];
  }
  const body = /** @type {{ result: { resourceSpans: ResourceSpans[] } }} */ (await answer.json());
  return body.result.resourceSpans.flatMap(({ resource, scopeSpans }) => {
    const named = resource.attributes.find((it) => it.key === 'service.name');
    const service = named?.value.stringValue ?? '';
    return scopeSpans.flatMap(({ spans }) => spans.map((span) => ({ ...span, service })));
  });
}

/**
 * `jaeger.exe`, downloaded into `dir` unless it is there already, once its SHA-256 is the one the
 * release publishes.
 * @param {string} dir
 */
async function download(dir) {
  mkdirSync(dir, { recursive: true });
  const exe = resolve(dir, NAME, 'jaeger.exe');
  if (!existsSync(exe)) {
    const zip = resolve(dir, `${NAME}.zip`);
    const answer = await fetch(ZIP);
    if (!answer.ok) {
      throw new Error(`cannot download Jaeger: ${String(answer.status)}`);
    }
    writeFileSync(zip, Buffer.from(await answer.arrayBuffer()));
    powershell(`Expand-Archive -Force -LiteralPath '${zip}' -DestinationPath '${dir}'`);
  }
  const hash = createHash('sha256');
  const chunks = /** @type {AsyncIterable<Buffer>} */ (createReadStream(exe));
  for await (const chunk of chunks) {
    hash.update(chunk);
  }
  const sha256 = hash.digest('hex');
  if (sha256 !== SHA256) {
    throw new Error(`${exe} is not the Jaeger the release published: its SHA-256 is ${sha256}`);
  }
  return exe;
}

/**
 * The configuration of a Jaeger that takes OTLP/HTTP on `otlp`, keeps traces in memory, and
 * answers queries on `query`, with gRPC queries on `grpc`. All on 127.0.0.1.
 * @param {number} otlp
 * @param {number} query
 * @param {number} grpc
 */
function configuration(otlp, query, grpc) {
  return `service:
  extensions: [jaeger_storage, jaeger_query]
  pipelines:
    traces:
      receivers: [otlp]
      exporters: [jaeger_storage_exporter]
  telemetry:
    metrics:
      level: none
    traces:
      level: none
extensions:
  jaeger_query:
    storage:
      traces: memory
    http:
      endpoint: 127.0.0.1:${String(query)}
    grpc:
      endpoint: 127.0.0.1:${String(grpc)}
  jaeger_storage:
    backends:
      memory:
        memory:
          max_traces: 1000
receivers:
  otlp:
    protocols:
      http:
        endpoint: 127.0.0.1:${String(otlp)}
exporters:
  jaeger_storage_exporter:
    trace_storage: memory
`;
}
