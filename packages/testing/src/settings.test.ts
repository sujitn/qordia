import { type ModuleContext, type ModuleManifest, defineModule } from '@qordia/module';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { createDesk } from './index';
import { manifest } from './manifest.fixture';

const toasts: ModuleManifest = {
  id: 'acme.toasts',
  version: '1.0.0',
  engine: '*',
  title: 'Toasts',
  main: 'index.js',
  contributes: {
    settings: { seconds: { type: 'integer', default: 5, minimum: 1 } },
  },
};

afterEach(() => {
  Reflect.deleteProperty(globalThis, 'fdc3');
});

describe('settings', () => {
  it("have the user's value, else their default, and the module hears each change", async () => {
    let context: ModuleContext | undefined;
    const definition = defineModule({
      activate(ctx) {
        context = ctx;
      },
    });
    await createDesk(manifest, { modules: [{ manifest: toasts, definition }] });
    // The desk is made once every module has activated.
    if (!context) throw new Error('the module has not activated');
    const { settings } = context;
    const heard: unknown[] = [];
    await settings.onChange('seconds', (value) => heard.push(value));

    await expect(settings.get('seconds')).resolves.toBe(5);
    await settings.set('seconds', 8);
    await expect(settings.get('seconds')).resolves.toBe(8);
    await settings.set('seconds', null);
    await vi.waitFor(() => {
      expect(heard).toEqual([8, 5]);
    });
    await expect(settings.set('seconds', 0)).rejects.toMatchObject({ code: 'invalid_input' });
    await expect(settings.get('missing')).rejects.toMatchObject({
      code: 'not_found',
      message: 'module `acme.toasts` declares no setting `missing`',
    });
  });
});
