import type { Context } from '@finos/fdc3-standard';
import { type ModuleContext, type ModuleManifest, defineModule } from '@qordia/module';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { type TestModule, createDesk } from './index';
import { instrument, manifest } from './manifest.fixture';

const audit: ModuleManifest = {
  id: 'acme.audit',
  version: '1.2.0',
  engine: '*',
  title: 'Audit log',
  main: 'index.js',
  permissions: ['apps.launch', 'auth.signOut'],
};

/** The audit module, which keeps its context and listens on the app channel `trades`. */
function auditModule(heard: Context[] = []): TestModule & { context: () => ModuleContext } {
  let context: ModuleContext | undefined;
  return {
    manifest: audit,
    definition: {
      async activate(ctx) {
        context = ctx;
        const trades = await ctx.fdc3.getOrCreateChannel('trades');
        await trades.addContextListener(null, (seen) => heard.push(seen));
      },
    },
    context: () => {
      if (!context) throw new Error('the module has not activated');
      return context;
    },
  };
}

afterEach(() => {
  vi.restoreAllMocks();
  Reflect.deleteProperty(globalThis, 'fdc3');
  Reflect.deleteProperty(globalThis, '__QORDIA__');
});

describe('modules', () => {
  it('run with their own context, and FDC3 knows them by their id', async () => {
    const heard: Context[] = [];
    const module = auditModule(heard);
    const desk = await createDesk(manifest, { modules: [module] });
    const ctx = module.context();

    expect(ctx.module).toEqual({
      id: 'acme.audit',
      version: '1.2.0',
      title: 'Audit log',
      permissions: ['apps.launch', 'auth.signOut'],
    });
    expect((await ctx.fdc3.getInfo()).appMetadata.appId).toBe('acme.audit');
    await ctx.window.show({ focus: true });
    await ctx.window.hide();
    const blotter = await desk.connect('blotter');
    const trades = await blotter.fdc3.getOrCreateChannel('trades');
    await trades.broadcast(instrument('MSFT'));
    await vi.waitFor(() => {
      expect(heard).toEqual([instrument('MSFT')]);
    });
    expect((await ctx.windows.open('chart')).appId).toBe('chart');
  });

  it('hear what permission they lack, and where to add it', async () => {
    const module = auditModule();
    await createDesk(manifest, { modules: [module] });

    await expect(module.context().workspaces.list()).rejects.toMatchObject({
      code: 'permission_denied',
      message:
        'module `acme.audit` needs the `workspaces.manage` permission in its qordia-module.json',
    });
  });

  it('deactivate when the user signs out', async () => {
    const deactivate = vi.fn();
    const module = auditModule();
    module.definition.deactivate = deactivate;
    const signedIn = { ...manifest, auth: { issuer: 'https://login.acme.example', clientId: 'q' } };
    await createDesk(signedIn, { modules: [module] });

    await module.context().auth.signOut();
    expect(deactivate).toHaveBeenCalledOnce();
  });

  it('fail to start a desk whose module fails to activate', async () => {
    const failing: TestModule = {
      manifest: audit,
      definition: { activate: () => Promise.reject(new Error('no audit store')) },
    };
    await expect(createDesk(manifest, { modules: [failing] })).rejects.toThrow('no audit store');
  });
});

describe("a desk's monitors", () => {
  it('tell modules once they change and settle, and not when they stay as they are', async () => {
    const module = auditModule();
    const desk = await createDesk(manifest, { modules: [module] });
    const { window } = module.context();
    const changed = vi.fn();
    await window.onMonitorsChange(changed);
    const area = { x: 0, y: 0, width: 2560, height: 1440 };
    const wide = { name: 'wide', area, work: { ...area, height: 1392 }, dpi: 144 };

    desk.setMonitors([wide]);
    expect(changed).toHaveBeenCalledTimes(1);
    // As a window still at 96 dpi sees it.
    await expect(window.monitors()).resolves.toEqual([wide]);
    desk.setMonitors([wide]);
    expect(changed).toHaveBeenCalledTimes(1);
  });
});

describe('defineModule', () => {
  it('runs nothing outside a module window', async () => {
    const activate = vi.fn();
    expect(defineModule({ activate })).toEqual({ activate });
    const failed = vi.spyOn(console, 'error');
    const desk = await createDesk(manifest);
    const blotter = await desk.connect('blotter');
    await blotter.install();

    defineModule({ activate });
    await blotter.windows.list();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(activate).not.toHaveBeenCalled();
    expect(failed).not.toHaveBeenCalled();
  });
});
