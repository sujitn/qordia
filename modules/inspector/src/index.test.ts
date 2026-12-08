// @vitest-environment happy-dom
import { type ModuleContext, type ModuleManifest, QordiaError, defineModule } from '@qordia/module';
import { createDesk } from '@qordia/testing';
import { afterEach, describe, expect, it, vi } from 'vitest';

import manifest from '../qordia-module.json';
import inspector, { AFTER_FAILURE, EVERY } from './index';

const desk: Parameters<typeof createDesk>[0] = {
  platform: { id: 'test', name: 'Test' },
  apps: [
    { appId: 'blotter', title: 'Blotter', type: 'web', details: { url: 'blotter/index.html' } },
  ],
};

afterEach(() => {
  vi.useRealTimers();
  document.body.replaceChildren();
  document.adoptedStyleSheets = [];
  Reflect.deleteProperty(globalThis, 'fdc3');
  Reflect.deleteProperty(globalThis, '__QORDIA__');
});

/**
 * A desk with the inspector, started as `--dev` does when `dev` is set. `reads` counts the
 * inspector's reads of the desk from then on.
 */
async function inspecting(dev: boolean) {
  let context: ModuleContext | undefined;
  const watched = defineModule({
    activate(ctx) {
      context = ctx;
      return inspector.activate(ctx);
    },
  });
  const started = await createDesk(desk, {
    dev,
    modules: [{ manifest: manifest as ModuleManifest, definition: watched }],
  });
  if (!context) throw new Error('the inspector has not activated');
  const reads = vi.spyOn(context.inspector, 'snapshot');
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  return { desk: started, context, reads };
}

/** Markup an app sends, which must show as text. */
const NAME = '<img src=x onerror=alert(1)>';

/**
 * A `--dev` desk where the blotter has broadcast an instrument named {@link NAME} on its user
 * channel, and the inspector shows it. `opened` is that context, opened by the user.
 */
async function showing() {
  const { desk: started, context, reads } = await inspecting(true);
  const { fdc3: blotter } = await started.connect('blotter');
  await blotter.joinUserChannel('fdc3.channel.1');
  await blotter.broadcast({ type: 'fdc3.instrument', name: NAME, id: { ticker: 'AAPL' } });
  await context.commands.execute('qordia.inspector.show');
  await vi.waitFor(() => {
    expect(document.body.textContent).toContain('broadcastRequest');
  });
  const opened = document.querySelector('details');
  if (!opened) throw new Error('no context shows');
  opened.open = true;
  opened.dispatchEvent(new Event('toggle'));
  return { blotter, reads, opened };
}

const json = (details: Element | null) => details?.querySelector('pre')?.textContent;

describe('the inspector', () => {
  it('shows the desk, with what apps send as text', async () => {
    const { opened } = await showing();
    const page = document.body.textContent;
    for (const seen of ['Blotter', 'qordia.inspector', 'desk.inspect', 'fdc3.channel.1']) {
      expect(page).toContain(seen);
    }
    expect(opened.querySelector('summary')?.textContent).toMatch(
      /^fdc3\.instrument · \d+ B · blotter/,
    );
    expect(json(opened)).toContain(NAME);
    expect(document.querySelector('img')).toBeNull();
  });

  it('reads again each second, and what the user opened stays open as contexts change', async () => {
    const { blotter, reads, opened } = await showing();
    const before = reads.mock.calls.length;
    await vi.advanceTimersByTimeAsync(EVERY);
    expect(reads.mock.calls.length).toBe(before + 1);
    // The same context, changed where it is.
    await blotter.broadcast({ type: 'fdc3.instrument', name: NAME, id: { ticker: 'MSFT' } });
    await vi.advanceTimersByTimeAsync(EVERY);
    expect(document.querySelector('details')).toBe(opened);
    expect(json(opened)).toContain('MSFT');
    // A new channel draws the channels again.
    const trades = await blotter.getOrCreateChannel('trades');
    await trades.broadcast({ type: 'fdc3.trade', id: { ref: 't1' } });
    await vi.advanceTimersByTimeAsync(EVERY);
    const again = document.querySelector('details');
    expect(again).not.toBe(opened);
    expect(again?.open).toBe(true);
    expect(json(again)).toContain('MSFT');
  });
});

describe('the inspector, as its window shows and hides', () => {
  it('reads no more once its window hides', async () => {
    const { context, reads } = await inspecting(true);
    await context.commands.execute('qordia.inspector.show');
    await vi.advanceTimersByTimeAsync(0);
    await context.window.hide();
    await vi.advanceTimersByTimeAsync(EVERY);
    const after = reads.mock.calls.length;
    await vi.advanceTimersByTimeAsync(EVERY * 5);
    expect(reads.mock.calls.length).toBe(after);
  });

  it('reads again a while after a failure, while its window shows', async () => {
    const { context, reads } = await inspecting(true);
    await context.commands.execute('qordia.inspector.show');
    await vi.advanceTimersByTimeAsync(0);
    const message = 'nobody is signed in to the desk';
    reads.mockRejectedValueOnce(new QordiaError({ code: 'unauthenticated', message }));
    await vi.advanceTimersByTimeAsync(EVERY);
    expect(document.body.textContent).toContain(message);
    const failed = reads.mock.calls.length;
    await vi.advanceTimersByTimeAsync(AFTER_FAILURE - 1);
    expect(reads.mock.calls.length).toBe(failed);
    await vi.advanceTimersByTimeAsync(1);
    expect(reads.mock.calls.length).toBe(failed + 1);
    expect(document.body.textContent).not.toContain(message);
    await vi.advanceTimersByTimeAsync(EVERY);
    expect(reads.mock.calls.length).toBe(failed + 2);
  });

  it('tells why, once, on a desk not started with --dev', async () => {
    const { context, reads } = await inspecting(false);
    expect(document.body.textContent).toContain(
      '`desk.inspect` works only on a desk started with `--dev`',
    );
    await context.commands.execute('qordia.inspector.show');
    await vi.advanceTimersByTimeAsync(EVERY * 10);
    expect(reads).toHaveBeenCalledOnce();
  });
});
