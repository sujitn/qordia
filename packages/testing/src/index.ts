/**
 * Runs apps against the real Qordia runtime, compiled to WebAssembly, without the shell: in
 * Vitest, Jest or a browser test runner.
 *
 * @packageDocumentation
 */
import type { DesktopAgent } from '@finos/fdc3-standard';
import { type Platform, createPlatform } from '@qordia/platform';
import {
  type DeskEvent,
  type Ipc,
  type PlatformError,
  type PlatformManifest,
  QordiaError,
  createConnection,
  installConnection,
} from '@qordia/protocol';
import {
  type AgentMessage,
  type ChooseIntent,
  QordiaMessaging,
  createDesktopAgent,
} from '@qordia/sdk-fdc3';

import init, { Desk, initSync } from '../wasm/agent.js';

/** A desk with the apps of one manifest. */
export interface TestDesk {
  /** Opens a window of `appId`, as the desk's user would. */
  connect(appId: string): Promise<TestApp>;
}

/** An app in a window of its own, with what its page gets. */
export interface TestApp extends Platform {
  /** Its `window.fdc3`. */
  fdc3: DesktopAgent;
  /**
   * Makes the test's page this app's page: `window.fdc3` and `@qordia/platform` are this app's,
   * for components under test.
   */
  install(): Promise<void>;
}

/** How a test desk behaves. */
export interface DeskOptions {
  /**
   * Called for each app another app starts, such as with `fdc3.open`, so the test can add the
   * listeners the real app would. Without it, the app connects and does nothing else.
   */
  onLaunch?: (appId: string, app: TestApp) => void | Promise<void>;
  /**
   * Picks the app or instance to handle an intent when the agent leaves the choice to the user,
   * as the user would in the runtime's resolver window. Without it, the user cancels.
   */
  chooseIntent?: ChooseIntent;
}

/** What the runtime did with one input. */
interface Done {
  messages: { to: string; message: AgentMessage }[];
  events: { to: string[]; event: DeskEvent }[];
  launches: { instanceId: string; appId: string }[];
  /** The calls it answered, by number. */
  answers: [number, Answer][];
}

type Answer = { Ok: unknown } | { Err: PlatformError };

/** How often the runtime hears that time has passed, in milliseconds. */
const TICK = 100;

/** Chooses no app, as a user who closes the resolver. */
const cancel: ChooseIntent = () => Promise.resolve();

/**
 * A desk for the apps of `manifest`, the platform manifest (`qordia.json`). Relative URLs in it
 * resolve as for a manifest served over https. If users sign in to the desk, one has, with the id
 * `alice`, and apps get a token for any scopes they declare.
 */
export async function createDesk(
  manifest: PlatformManifest,
  options: DeskOptions = {},
): Promise<TestDesk> {
  await loadRuntime();
  return new WasmDesk(
    deskCall(() => new Desk(JSON.stringify(manifest), now())),
    options,
  );
}

class WasmDesk implements TestDesk {
  readonly #desk: Desk;
  readonly #options: DeskOptions;
  readonly #agents = new Map<string, QordiaMessaging>();
  /** Where each page that watches events gets them. */
  readonly #watchers = new Map<string, (event: unknown) => void>();
  readonly #answers = new Map<number, Answer>();
  #calls = 0;

  constructor(desk: Desk, options: DeskOptions) {
    this.#desk = desk;
    this.#options = options;
  }

  async connect(appId: string): Promise<TestApp> {
    return this.#start(
      deskCall(() => this.#desk.open(appId)),
      appId,
    );
  }

  async #start(instanceId: string, appId: string): Promise<TestApp> {
    const joined = deskCall(() => this.#desk.connect(instanceId, now()));
    const ipc = this.#ipc(instanceId);
    const messaging = new QordiaMessaging({ appId, instanceId }, (message) =>
      ipc.invoke('fdc3_post', { message }),
    );
    this.#agents.set(instanceId, messaging);
    this.#deliver(joined);
    const fdc3 = createDesktopAgent(messaging, this.#options.chooseIntent ?? cancel);
    await fdc3.connect();
    const connection = createConnection(ipc);
    const install = (): Promise<void> => {
      installConnection(connection);
      Object.assign(globalThis, { fdc3 });
      // A test may run without a DOM, where nothing waits for the event.
      if ('dispatchEvent' in globalThis) {
        globalThis.dispatchEvent(new Event('fdc3Ready'));
      }
      return Promise.resolve();
    };
    return { ...createPlatform(connection), fdc3, install };
  }

  /** What carries the calls of the page in the window of `instanceId`. */
  #ipc(instanceId: string): Ipc {
    return {
      invoke: async <T>(command: string, args: Record<string, unknown> = {}) => {
        if (command === 'watch_events') {
          this.#watchers.set(instanceId, args['channel'] as (event: unknown) => void);
          return undefined as T;
        }
        const answer = await this.#call(instanceId, command, JSON.stringify(args));
        if ('Ok' in answer) {
          return answer.Ok as T;
        }
        throw QordiaError.from(answer.Err);
      },
      channel: (onMessage) => onMessage,
    };
  }

  async #call(instanceId: string, command: string, args: string): Promise<Answer> {
    const call = this.#calls++;
    this.#deliver(deskCall(() => this.#desk.call(call, instanceId, command, args, now())));
    for (;;) {
      const answer = this.#answers.get(call);
      if (answer) {
        this.#answers.delete(call);
        return answer;
      }
      await new Promise((resolve) => setTimeout(resolve, TICK));
      this.#deliver(deskCall(() => this.#desk.tick(now())));
    }
  }

  /** Delivers what the runtime sent, once it is done with the input that led to it. */
  #deliver(json: string): void {
    const done = JSON.parse(json) as Done;
    for (const { to, message } of done.messages) {
      this.#agents.get(to)?.receive(message);
    }
    for (const { to, event } of done.events) {
      for (const instanceId of to) {
        this.#watchers.get(instanceId)?.(event);
      }
    }
    for (const { instanceId, appId } of done.launches) {
      this.#launch(instanceId, appId).catch((error: unknown) => {
        console.error(`Qordia: the test desk could not start ${appId}`, error);
      });
    }
    for (const [call, answer] of done.answers) {
      this.#answers.set(call, answer);
    }
  }

  async #launch(instanceId: string, appId: string): Promise<void> {
    const app = await this.#start(instanceId, appId);
    await this.#options.onLaunch?.(appId, app);
  }
}

function now(): bigint {
  return BigInt(Date.now());
}

/** Calls the runtime, turning the text it throws into an `Error`. */
function deskCall<T>(call: () => T): T {
  try {
    return call();
  } catch (error) {
    throw error instanceof Error ? error : new Error(String(error));
  }
}

let loaded: Promise<void> | undefined;

/** The runtime, next to this module. */
const WASM = '../wasm/agent_bg.wasm';

/** Loads the runtime once: from disk under Node, even with a DOM, and by fetch in a browser. */
function loadRuntime(): Promise<void> {
  loaded ??= (async () => {
    if (import.meta.url.startsWith('file:')) {
      const { readFile } = await import('node:fs/promises');
      // Given the path as a literal, Vite would make this a URL on its own server.
      initSync({ module: await readFile(new URL(WASM, import.meta.url)) });
    } else {
      await init({ module_or_path: new URL('../wasm/agent_bg.wasm', import.meta.url) });
    }
  })().catch((error: unknown) => {
    loaded = undefined;
    throw error;
  });
  return loaded;
}
