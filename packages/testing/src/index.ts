/**
 * Runs FDC3 apps against the real Qordia desktop agent, compiled to WebAssembly, without the
 * shell: in Vitest, Jest or a browser test runner.
 *
 * @packageDocumentation
 */
import type { DesktopAgent, IntentResolver } from '@finos/fdc3-standard';
import type { PlatformManifest } from '@qordia/protocol';
import { QordiaMessaging, createDesktopAgent } from '@qordia/sdk-fdc3';

import init, { Desk, initSync } from '../wasm/agent.js';

/** A desk with the apps of one manifest, connected to the real agent. */
export interface TestDesk {
  /** Starts an instance of `appId` and returns its connected `window.fdc3`. */
  connect(appId: string): Promise<DesktopAgent>;
}

interface Delivery {
  to: string;
  message: Parameters<QordiaMessaging['receive']>[0];
}

/** Chooses no app, as a user who closes the resolver. */
const CANCELLING_RESOLVER: IntentResolver = {
  connect: () => Promise.resolve(),
  disconnect: () => Promise.resolve(),
  chooseIntent: () => Promise.resolve(),
};

/** A desk for the apps of `manifest`, the platform manifest (`qordia.json`). */
export async function createDesk(manifest: PlatformManifest): Promise<TestDesk> {
  await loadAgent();
  const desk = agentCall(() => new Desk(JSON.stringify(manifest)));
  const instances = new Map<string, QordiaMessaging>();
  // Deliveries are queued so each instance gets them in order and after the call returns,
  // as over IPC.
  const deliver = (json: string): void => {
    for (const { to, message } of JSON.parse(json) as Delivery[]) {
      queueMicrotask(() => instances.get(to)?.receive(message));
    }
  };
  return {
    async connect(appId) {
      const instanceId = agentCall(() => desk.connect(appId, now()));
      const send = (json: string): void => {
        deliver(agentCall(() => desk.receive(instanceId, json, now())));
      };
      const messaging = new QordiaMessaging({ appId, instanceId }, send);
      instances.set(instanceId, messaging);
      const agent = createDesktopAgent(messaging, CANCELLING_RESOLVER);
      await agent.connect();
      return agent;
    },
  };
}

function now(): bigint {
  return BigInt(Date.now());
}

/** Calls the agent, turning the text it throws into an `Error`. */
function agentCall<T>(call: () => T): T {
  try {
    return call();
  } catch (error) {
    throw error instanceof Error ? error : new Error(String(error));
  }
}

let loaded: Promise<void> | undefined;

/** Loads the agent once: from disk under Node, by fetch in a browser. */
function loadAgent(): Promise<void> {
  loaded ??= (async () => {
    const wasm = new URL('../wasm/agent_bg.wasm', import.meta.url);
    if (wasm.protocol === 'file:') {
      const { readFile } = await import('node:fs/promises');
      initSync({ module: await readFile(wasm) });
    } else {
      await init({ module_or_path: wasm });
    }
  })().catch((error: unknown) => {
    loaded = undefined;
    throw error;
  });
  return loaded;
}
