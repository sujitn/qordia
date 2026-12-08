import type { DesktopAgent } from '@finos/fdc3-standard';
import type { Ipc } from '@qordia/protocol';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { createDesktopAgent } from '../api/v3';
import { answer } from './agent.fixture';
import { type Target, askUser, install } from './install';

const implementationMetadata = { fdc3Version: '3.0', provider: 'Qordia' };

/** What the desktop agent answers each request the proxy makes here with. */
const PAYLOADS = {
  getCurrentChannelRequest: { channel: null },
  addEventListenerRequest: { listenerUUID: 'l1' },
  getInfoRequest: { implementationMetadata },
};

/** A window with nothing but events, as the desktop agent needs. */
class FakeWindow extends EventTarget implements Target {
  fdc3?: DesktopAgent;
  ready = false;

  constructor() {
    super();
    this.addEventListener('fdc3Ready', () => (this.ready = true));
  }

  close(): void {
    throw new Error('replaced by install');
  }
}

/**
 * A runtime that records each call. `fdc3_connect` waits for `join`, the desktop agent answers
 * each post, and other commands answer `answers`.
 */
function fakeRuntime(answers: Record<string, unknown> = {}) {
  const calls: { command: string; args: Record<string, unknown> | undefined }[] = [];
  let receive: (message: unknown) => void = () => undefined;
  let join: (joined: boolean) => void = () => undefined;
  const joined = new Promise<void>((resolve, reject) => {
    join = (ok) => {
      if (ok) {
        resolve();
      } else {
        reject(new Error('not an app window'));
      }
    };
  });
  const ipc: Ipc = {
    invoke: <T>(command: string, args?: Record<string, unknown>) => {
      calls.push({ command, args });
      if (command === 'fdc3_post') {
        queueMicrotask(() => {
          answer(String(args?.['message']), PAYLOADS, receive);
        });
      }
      const answered = command === 'fdc3_connect' ? joined : Promise.resolve(answers[command]);
      return answered as Promise<T>;
    },
    channel: (onMessage) => {
      receive = onMessage;
      return 'channel';
    },
  };
  return { ipc, calls, join };
}

/** A window with the desktop agent installed, over a fake runtime, in a page that has loaded. */
function installed(loaded: Promise<unknown> = Promise.resolve()) {
  const runtime = fakeRuntime();
  const target = new FakeWindow();
  const chart = { appId: 'chart', instanceId: 'c1' };
  const fdc3 = install(target, chart, runtime.ipc, loaded, createDesktopAgent);
  return { runtime, target, fdc3 };
}

describe('install', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('sets window.fdc3 at once, and holds calls and fdc3Ready until it has connected', async () => {
    const { runtime, target, fdc3 } = installed();
    expect(target.fdc3).toBe(fdc3);
    const info = fdc3.getInfo();
    await vi.waitFor(() => {
      expect(runtime.calls).toEqual([{ command: 'fdc3_connect', args: { channel: 'channel' } }]);
    });
    expect(target.ready).toBe(false);

    runtime.join(true);
    await expect(info).resolves.toMatchObject(implementationMetadata);
    await vi.waitFor(() => {
      expect(target.ready).toBe(true);
    });
    const posted = runtime.calls.slice(1).map((call) => call.command);
    expect(posted.every((command) => command === 'fdc3_post')).toBe(true);
  });

  it('joins the desktop agent only once the page has loaded', async () => {
    let load: (value?: unknown) => void = () => undefined;
    const { runtime, target } = installed(new Promise((resolve) => (load = resolve)));
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(runtime.calls).toEqual([]);
    expect(target.fdc3).toBeDefined();

    load();

    await vi.waitFor(() => {
      expect(runtime.calls.map((call) => call.command)).toContain('fdc3_connect');
    });
  });

  it('fires no fdc3Ready when the window cannot join the desktop agent', async () => {
    const report = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const { runtime, target } = installed();

    runtime.join(false);

    await vi.waitFor(() => {
      expect(report).toHaveBeenCalledWith(
        'Qordia: window.fdc3 could not connect to the desktop agent',
        expect.any(Error),
      );
    });
    expect(target.ready).toBe(false);
  });

  it('reports a window that cannot close', async () => {
    const report = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const { runtime, target } = installed();
    vi.spyOn(runtime.ipc, 'invoke').mockRejectedValue(new Error('gone'));

    target.close();

    await vi.waitFor(() => {
      expect(report).toHaveBeenCalledWith('Qordia: the window could not close', expect.any(Error));
    });
  });

  it('closes the window through the runtime', () => {
    const { runtime, target } = installed();

    target.close();

    expect(runtime.calls.at(-1)).toEqual({ command: 'close_window', args: undefined });
  });
});

describe('askUser', () => {
  const appIntents = [{ intent: { name: 'ViewChart' }, apps: [{ appId: 'chart' }] }];
  const context = { type: 'fdc3.instrument' };

  it("answers with the user's pick, asked with the raise's context", async () => {
    const choice = { intent: 'ViewChart', appId: { appId: 'chart' } };
    const runtime = fakeRuntime({ fdc3_choose_intent: choice });

    await expect(askUser(runtime.ipc)(appIntents, context)).resolves.toEqual(choice);
    const args = { appIntents, context };
    expect(runtime.calls).toEqual([{ command: 'fdc3_choose_intent', args }]);
  });

  it('answers nothing when the user cancels', async () => {
    const runtime = fakeRuntime({ fdc3_choose_intent: null });

    await expect(askUser(runtime.ipc)(appIntents, context)).resolves.toBeUndefined();
  });
});
