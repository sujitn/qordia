import type { DesktopAgent } from '@finos/fdc3-standard';
import type { Monitor } from '@qordia/protocol';
import { describe, expect, it, vi } from 'vitest';

import { createContext } from './context';
import { audit, fakePage } from './page.fixture';

const area = { x: 0, y: 0, width: 1920, height: 1080 };
const main: Monitor = { name: 'main', area, work: { ...area, height: 1040 }, dpi: 96 };

describe("a module's ctx.window", () => {
  it('places the window in whole pixels, on the monitors the runtime lists', async () => {
    const { connection, calls } = fakePage({ list_monitors: [main] });
    const { window } = createContext(audit, connection, {} as DesktopAgent);

    await expect(window.monitors()).resolves.toEqual([main]);
    await window.setBounds({
      position: { x: 770.5, y: 350.2 },
      size: { width: 380, height: 340.6 },
    });
    await window.setBounds({ size: { width: 400, height: 300 } });

    expect(calls).toEqual([
      ['list_monitors', undefined],
      ['move_window', { position: { x: 771, y: 350 } }],
      ['resize_window', { size: { width: 380, height: 341 } }],
      ['resize_window', { size: { width: 400, height: 300 } }],
    ]);
  });

  it('places it by moving first and asking again with the monitors then', async () => {
    const { connection, calls } = fakePage({ list_monitors: [main] });
    const { window } = createContext(audit, connection, {} as DesktopAgent);
    const asked: Monitor[][] = [];

    await window.place((monitors) => {
      asked.push(monitors);
      return { position: { x: 1500, y: 700 }, size: { width: 360, height: 300 } };
    });

    expect(asked).toEqual([[main], [main]]);
    expect(calls).toEqual([
      ['list_monitors', undefined],
      ['move_window', { position: { x: 1500, y: 700 } }],
      ['list_monitors', undefined],
      ['move_window', { position: { x: 1500, y: 700 } }],
      ['resize_window', { size: { width: 360, height: 300 } }],
    ]);
  });

  it('calls back as the monitors change, until it stops listening', async () => {
    const { connection, hear } = fakePage();
    const { window } = createContext(audit, connection, {} as DesktopAgent);
    const changed = vi.fn();

    const listener = await window.onMonitorsChange(changed);
    hear({ type: 'monitors.changed' });
    hear({ type: 'setting.changed', setting: 'position', value: 'top' });
    await listener.unsubscribe();
    hear({ type: 'monitors.changed' });

    expect(changed).toHaveBeenCalledTimes(1);
  });

  it('logs a monitors change handler that fails', async () => {
    const { connection, hear } = fakePage();
    const { window } = createContext(audit, connection, {} as DesktopAgent);
    const logged = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const gone = new Error('the window is gone');

    await window.onMonitorsChange(() => Promise.reject(gone));
    hear({ type: 'monitors.changed' });

    await vi.waitFor(() => {
      expect(logged).toHaveBeenCalledWith('Qordia: a monitors change handler failed', gone);
    });
    logged.mockRestore();
  });
});
