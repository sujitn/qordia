import { type WindowEvent, app, events, windows } from '@qordia/platform';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { type TestApp, createDesk } from './index';
import { manifest } from './manifest.fixture';

/** A blotter, which controls its own windows only, and a chart, which may open and control any. */
async function apps(): Promise<{ blotter: TestApp; chart: TestApp }> {
  const desk = await createDesk(manifest);
  return { blotter: await desk.connect('blotter'), chart: await desk.connect('chart') };
}

describe('windows', () => {
  it('opens, places, focuses and closes a window, and tells each event', async () => {
    const { chart } = await apps();
    const size = { width: 300, height: 500 };
    const opened = await chart.windows.open('blotter', { position: { x: 700, y: 100 }, size });
    expect(opened).toMatchObject({ appId: 'blotter', position: { x: 700, y: 100 }, size });
    const { instanceId } = opened;
    const heard: WindowEvent[] = [];
    await chart.windows.onEvent(instanceId, (event) => heard.push(event));

    await chart.windows.move(instanceId, { x: 10.4, y: 19.6 });
    await chart.windows.resize(instanceId, { width: 400.2, height: 300 });
    await chart.windows.focus((await chart.windows.current()).instanceId);
    await chart.windows.focus(instanceId);
    await chart.windows.close(instanceId);

    expect(heard.map((event) => event.type)).toEqual([
      'window.moved',
      'window.resized',
      'window.blurred',
      'window.focused',
      'app.closed',
    ]);
    expect(heard.at(-1)?.window).toMatchObject({
      position: { x: 10, y: 20 },
      size: { width: 400, height: 300 },
    });
  });

  it("lists and controls only the app's own windows without windows.manage", async () => {
    const { blotter, chart } = await apps();
    const other = await chart.windows.current();

    const own = await blotter.windows.list();

    expect(own.map((window) => window.appId)).toEqual(['blotter']);
    expect(await chart.windows.list()).toHaveLength(2);
    const denied = { name: 'QordiaError', code: 'permission_denied' };
    await expect(blotter.windows.close(other.instanceId)).rejects.toMatchObject(denied);
    await expect(blotter.windows.open('chart')).rejects.toMatchObject(denied);
  });
});

describe('events', () => {
  it('calls the handlers of one type until they unsubscribe, even after one fails', async () => {
    const report = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const { chart } = await apps();
    const opened: string[] = [];
    await chart.events.on('app.launched', () => {
      throw new Error('a bug in the app');
    });
    const listener = await chart.events.on('app.launched', (event) => {
      opened.push(event.window.appId);
    });

    await chart.windows.open('blotter');
    await listener.unsubscribe();
    await chart.windows.open('blotter');

    expect(opened).toEqual(['blotter']);
    expect(report).toHaveBeenCalledTimes(2);
    report.mockRestore();
  });
});

describe('install', () => {
  afterEach(() => {
    Reflect.deleteProperty(globalThis, '__QORDIA__');
    Reflect.deleteProperty(globalThis, 'fdc3');
  });

  it("makes the page's own platform and window.fdc3 the app's", async () => {
    const unavailable = { name: 'QordiaError', code: 'unavailable' };
    await expect(windows.current()).rejects.toMatchObject(unavailable);
    await expect(events.on('app.closed', vi.fn())).rejects.toMatchObject(unavailable);
    const { chart } = await apps();

    await chart.install();

    expect(await app.getManifest()).toMatchObject({ appId: 'chart', title: 'Chart' });
    expect(await windows.current()).toEqual(await chart.windows.current());
    expect(globalThis).toHaveProperty('fdc3', chart.fdc3);
  });

  it('moves the page to another desk, with its events', async () => {
    const { chart: before } = await apps();
    await before.install();
    await events.on('app.launched', vi.fn());
    const { chart } = await apps();
    await chart.install();
    const launched = vi.fn();
    await events.on('app.launched', launched);

    await chart.windows.open('blotter');

    expect(launched).toHaveBeenCalledTimes(1);
  });
});
