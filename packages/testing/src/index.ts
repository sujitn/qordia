/**
 * Runs FDC3 apps against the real Qordia desktop agent, compiled to WebAssembly, without the
 * shell: in Vitest, Jest or a browser test runner.
 *
 * @packageDocumentation
 */
import type { DesktopAgent } from '@finos/fdc3-standard';
import type { PlatformManifest } from '@qordia/protocol';
import {
  type AgentMessage,
  type ChooseIntent,
  QordiaMessaging,
  createDesktopAgent,
} from '@qordia/sdk-fdc3';

import init, { Desk, initSync } from '../wasm/agent.js';

/** A desk with the apps of one manifest, connected to the real agent. */
export interface TestDesk {
  /** Starts an instance of `appId` and returns its connected `window.fdc3`. */
  connect(appId: string): Promise<DesktopAgent>;
}

/** How a test desk behaves. */
export interface DeskOptions {
  /**
   * Called for each app instance the agent starts, such as for `fdc3.open`, with its
   * connected `window.fdc3`, so the test can add the listeners the real app would. Without
   * it, a started instance connects and does nothing else.
   */
  onLaunch?: (appId: string, fdc3: DesktopAgent) => void | Promise<void>;
  /**
   * Picks the app or instance to handle an intent when the agent leaves the choice to the user,
   * as the user would in the runtime's resolver window. Without it, the user cancels.
   */
  chooseIntent?: ChooseIntent;
}

/** What the runtime did with one call. */
interface Done {
  messages: { to: string; message: AgentMessage }[];
  launches: { instanceId: string; appId: string }[];
}

/** Chooses no app, as a user who closes the resolver. */
const cancel: ChooseIntent = () => Promise.resolve();

/**
 * A desk for the apps of `manifest`, the platform manifest (`qordia.json`). Relative URLs in it
 * resolve as for a manifest served over https.
 */
export async function createDesk(
  manifest: PlatformManifest,
  options: DeskOptions = {},
): Promise<TestDesk> {
  await loadAgent();
  const desk = agentCall(() => new Desk(JSON.stringify(manifest)));
  const instances = new Map<string, QordiaMessaging>();

  function deliver(json: string): void {
    const done = JSON.parse(json) as Done;
    for (const { to, message } of done.messages) {
      instances.get(to)?.receive(message);
    }
    for (const { instanceId, appId } of done.launches) {
      launch(instanceId, appId).catch((error: unknown) => {
        console.error(`Qordia: the test desk could not start ${appId}`, error);
      });
    }
  }

  async function start(instanceId: string, appId: string): Promise<DesktopAgent> {
    const send = (json: string): void => {
      deliver(agentCall(() => desk.receive(instanceId, json, now())));
    };
    const connected = agentCall(() => desk.connect(instanceId, now()));
    const messaging = new QordiaMessaging({ appId, instanceId }, send);
    instances.set(instanceId, messaging);
    deliver(connected);
    const agent = createDesktopAgent(messaging, options.chooseIntent ?? cancel);
    await agent.connect();
    return agent;
  }

  async function launch(instanceId: string, appId: string): Promise<void> {
    const fdc3 = await start(instanceId, appId);
    await options.onLaunch?.(appId, fdc3);
  }

  return {
    connect: async (appId) => {
      const instanceId = agentCall(() => desk.open(appId));
      return start(instanceId, appId);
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
