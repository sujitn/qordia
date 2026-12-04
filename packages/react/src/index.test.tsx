// @vitest-environment happy-dom
import { type TestApp, createDesk } from '@qordia/testing';
import { cleanup, renderHook, waitFor } from '@testing-library/react';
import { StrictMode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  useClearContext,
  useFdc3Context,
  useIntentListener,
  useUserChannel,
  useWindow,
} from './index';

const manifest: Parameters<typeof createDesk>[0] = {
  platform: { id: 'test', name: 'Test' },
  apps: ['blotter', 'chart'].map((appId) => ({
    appId,
    title: appId,
    type: 'web',
    details: { url: `${appId}/index.html` },
  })),
};
const AAPL = { type: 'fdc3.instrument', id: { ticker: 'AAPL' } };
const MSFT = { type: 'fdc3.instrument', id: { ticker: 'MSFT' } };
const RED = 'fdc3.channel.1';

/** The test's page is the chart's, next to a blotter on the red channel. */
let blotter: TestApp;
let chart: TestApp;

beforeEach(async () => {
  const desk = await createDesk(manifest);
  blotter = await desk.connect('blotter');
  chart = await desk.connect('chart');
  await blotter.fdc3.joinUserChannel(RED);
  await chart.install();
});

afterEach(cleanup);

const strict = { wrapper: StrictMode };

describe('useFdc3Context', () => {
  it('follows the contexts of its type on the user channel', async () => {
    await chart.fdc3.joinUserChannel(RED);
    const { result } = renderHook(() => useFdc3Context('fdc3.instrument'), strict);
    expect(result.current).toBeNull();

    await blotter.fdc3.broadcast(AAPL);
    await waitFor(() => {
      expect(result.current?.context).toEqual(AAPL);
    });
    await blotter.fdc3.broadcast({ type: 'fdc3.contact', id: {} });
    await blotter.fdc3.broadcast(MSFT);
    await waitFor(() => {
      expect(result.current?.context).toEqual(MSFT);
    });
    expect(result.current?.metadata.source.appId).toBe('blotter');
  });
});

describe('useClearContext', () => {
  it('clears the user channel', async () => {
    const red = await blotter.fdc3.getOrCreateChannel(RED);
    await red.broadcast(AAPL);
    const { result } = renderHook(() => useClearContext(), strict);
    await result.current();
    expect(await red.getCurrentContext()).toEqual(AAPL);

    await chart.fdc3.joinUserChannel(RED);
    await result.current('fdc3.contact');
    expect(await red.getCurrentContext()).toEqual(AAPL);
    await result.current();
    expect(await red.getCurrentContext()).toBeNull();
  });
});

describe('useIntentListener', () => {
  it('handles an intent once, with the latest handler, while mounted', async () => {
    const [first, latest] = [vi.fn(), vi.fn()];
    const { rerender, unmount } = renderHook(
      ({ handler }) => {
        useIntentListener('ViewChart', handler);
      },
      { ...strict, initialProps: { handler: first } },
    );
    rerender({ handler: latest });
    const { instanceId } = await chart.windows.current();
    const target = { appId: 'chart', instanceId };
    await waitFor(() => blotter.fdc3.raiseIntent('ViewChart', AAPL, target));

    await waitFor(() => {
      expect(latest).toHaveBeenCalledTimes(1);
    });
    expect(latest.mock.calls[0]?.[0]).toEqual(AAPL);
    expect(first).not.toHaveBeenCalled();

    unmount();
    await waitFor(async () => {
      await expect(blotter.fdc3.raiseIntent('ViewChart', AAPL, target)).rejects.toThrow();
    });
  });

  it('hands over to the next component for the same intent', async () => {
    const report = vi.spyOn(console, 'error');
    const [first, next] = [vi.fn(), vi.fn()];
    const listen = (handler: () => void) =>
      renderHook(() => {
        useIntentListener('ViewChart', handler);
      });
    const { unmount } = listen(first);
    const { instanceId } = await chart.windows.current();
    const target = { appId: 'chart', instanceId };
    await waitFor(() => blotter.fdc3.raiseIntent('ViewChart', AAPL, target));

    unmount();
    listen(next);

    await waitFor(async () => {
      await blotter.fdc3.raiseIntent('ViewChart', MSFT, target);
      expect(next).toHaveBeenCalled();
    });
    expect(report).not.toHaveBeenCalled();
    report.mockRestore();
  });
});

describe('useUserChannel', () => {
  it('follows the channel the window is on', async () => {
    const { result } = renderHook(() => useUserChannel(), strict);

    await chart.fdc3.joinUserChannel(RED);
    await waitFor(() => {
      expect(result.current?.id).toBe(RED);
    });
    await chart.fdc3.joinUserChannel('fdc3.channel.2');
    await waitFor(() => {
      expect(result.current?.id).toBe('fdc3.channel.2');
    });
    await chart.fdc3.leaveCurrentChannel();
    await waitFor(() => {
      expect(result.current).toBeNull();
    });
  });
});

describe('useWindow', () => {
  it('follows the window of the page', async () => {
    const { result } = renderHook(() => useWindow(), strict);
    await waitFor(() => {
      expect(result.current?.appId).toBe('chart');
    });
    const { instanceId } = await chart.windows.current();

    await chart.windows.move(instanceId, { x: 40, y: 50 });

    await waitFor(() => {
      expect(result.current?.position).toEqual({ x: 40, y: 50 });
    });
  });
});

it('waits for window.fdc3', async () => {
  Reflect.deleteProperty(globalThis, 'fdc3');
  const { result } = renderHook(() => useUserChannel(), strict);

  await chart.fdc3.joinUserChannel(RED);
  expect(result.current).toBeNull();
  await chart.install();

  await waitFor(() => {
    expect(result.current?.id).toBe(RED);
  });
});

it('reports a subscription that fails', async () => {
  const report = vi.spyOn(console, 'error').mockImplementation(() => undefined);
  Reflect.deleteProperty(globalThis, '__QORDIA__');

  const { result } = renderHook(() => useWindow());

  await waitFor(() => {
    expect(report).toHaveBeenCalledWith(
      'Qordia: a hook could not follow the runtime',
      expect.any(Error),
    );
  });
  expect(result.current).toBeNull();
  report.mockRestore();
});
