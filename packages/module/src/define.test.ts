import type { DesktopAgent } from '@finos/fdc3-standard';
import { type Connection, type DeskEvent, type ModuleInfo, QordiaError } from '@qordia/protocol';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { defineModule, runModule } from './define';

const audit: ModuleInfo = { id: 'acme.audit', version: '1.0.0', title: 'Audit log' };
const fdc3 = {} as DesktopAgent;

/** The page of `module`, or of an app: its connection, and the user signing out. */
function modulePage(module: ModuleInfo | null = audit) {
  const watchers: ((event: DeskEvent) => void)[] = [];
  const connection: Connection = {
    invoke: <T>(command: string) =>
      Promise.resolve((command === 'current_module' ? module : null) as T),
    watch: (handler) => {
      watchers.push(handler);
      return Promise.resolve({ unsubscribe: () => Promise.resolve() });
    },
  };
  const signOut = (): void => {
    for (const watcher of watchers) {
      watcher({ type: 'session.changed', state: 'signedOut' });
    }
  };
  return { connection, signOut, watchers };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('runModule', () => {
  it('deactivates once, when the page goes away or the user signs out', async () => {
    const window = new EventTarget();
    vi.stubGlobal('addEventListener', window.addEventListener.bind(window));
    const deactivate = vi.fn();
    const page = modulePage();
    await runModule({ activate: vi.fn(), deactivate }, page.connection, fdc3);

    window.dispatchEvent(new Event('pagehide'));
    page.signOut();
    expect(deactivate).toHaveBeenCalledOnce();
  });

  it("refuses an app's page", async () => {
    const activate = vi.fn();
    await expect(runModule({ activate }, modulePage(null).connection, fdc3)).rejects.toThrow(
      "this page is an app's, not a module's",
    );
    expect(activate).not.toHaveBeenCalled();
  });

  it('never deactivates a module that failed to activate', async () => {
    const deactivate = vi.fn();
    const page = modulePage();
    const activate = () => Promise.reject(new Error('no audit store'));
    await expect(runModule({ activate, deactivate }, page.connection, fdc3)).rejects.toThrow(
      'no audit store',
    );
    expect(page.watchers).toEqual([]);
  });

  it('logs a deactivate that throws', async () => {
    const failed = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const page = modulePage();
    const deactivate = (): void => {
      throw new Error('flush failed');
    };
    await runModule({ activate: vi.fn(), deactivate }, page.connection, fdc3);

    page.signOut();
    await vi.waitFor(() => {
      const what = 'Qordia: module acme.audit failed to deactivate';
      expect(failed).toHaveBeenCalledWith(what, new Error('flush failed'));
    });
  });
});

describe('defineModule', () => {
  it("logs a module's failure, a refusal included", async () => {
    const failed = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    vi.stubGlobal('fdc3', fdc3);
    vi.stubGlobal('__QORDIA__', modulePage().connection);
    const message = 'module `acme.audit` needs the `workspaces.manage` permission';
    const denied = new QordiaError({ code: 'permission_denied', message });

    defineModule({ activate: () => Promise.reject(denied) });
    await vi.waitFor(() => {
      expect(failed).toHaveBeenCalledWith('Qordia: the module failed to start', denied);
    });
  });
});
