import { afterEach, describe, expect, it, vi } from 'vitest';

import { createDesk } from './index';
import { manifest } from './manifest.fixture';

const auth = {
  issuer: 'https://login.acme.example',
  clientId: 'desk',
  scopes: ['trades', 'profile'],
};

/** The test desk, where users sign in, and the blotter may use `trades` and sign them out. */
const signedIn: typeof manifest = {
  ...manifest,
  auth,
  apps: manifest.apps.map((app) =>
    app.appId === 'blotter'
      ? {
          ...app,
          permissions: ['auth.signOut'],
          auth: { scopes: ['openid', 'profile', 'trades'] },
        }
      : app,
  ),
};

describe('auth', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('gives an app tokens and the user, as far as its scopes go', async () => {
    const desk = await createDesk(signedIn);
    const blotter = await desk.connect('blotter');
    const chart = await desk.connect('chart');

    expect(await blotter.auth.getToken(['trades'])).toContain('trades');
    expect(await blotter.auth.getUser()).toEqual({ id: 'alice', name: 'Alice' });
    const denied = { name: 'QordiaError', code: 'permission_denied' };
    await expect(blotter.auth.getToken(['payments'])).rejects.toMatchObject(denied);
    await expect(chart.auth.getToken(['trades'])).rejects.toMatchObject(denied);
    await expect(chart.auth.getUser()).rejects.toMatchObject(denied);
    await expect(chart.auth.signOut()).rejects.toMatchObject(denied);
  });

  it('tells every app when the user signs out', async () => {
    const desk = await createDesk(signedIn);
    const blotter = await desk.connect('blotter');
    const chart = await desk.connect('chart');
    const [signedOut, changed, moved] = [vi.fn(), vi.fn(), vi.fn()];
    await chart.auth.onSignOut(signedOut);
    await chart.auth.onSessionChange(changed);
    const { instanceId } = await chart.windows.current();
    await chart.windows.move(instanceId, { x: 10, y: 20 });
    await chart.windows.onEvent(instanceId, moved);

    await blotter.auth.signOut();

    expect(signedOut).toHaveBeenCalledTimes(1);
    expect(changed.mock.calls).toEqual([['signedOut']]);
    expect(moved).not.toHaveBeenCalled();
    const ended = { name: 'QordiaError', code: 'unauthenticated' };
    await expect(blotter.auth.getToken(['trades'])).rejects.toMatchObject(ended);
    await expect(desk.connect('chart')).rejects.toThrow('nobody is signed in');
  });

  it('does not take a locked desk for a sign-out', async () => {
    const desk = await createDesk({ ...signedIn, auth: { ...auth, session: { maxMinutes: 60 } } });
    const blotter = await desk.connect('blotter');
    const [signedOut, changed] = [vi.fn(), vi.fn()];
    await blotter.auth.onSignOut(signedOut);
    await blotter.auth.onSessionChange(changed);

    vi.useFakeTimers({ toFake: ['Date'], now: Date.now() + 60 * 60_000 });
    const ended = { name: 'QordiaError', code: 'unauthenticated' };
    await expect(blotter.auth.getToken(['trades'])).rejects.toMatchObject(ended);

    expect(changed.mock.calls).toEqual([['expired']]);
    expect(signedOut).not.toHaveBeenCalled();
  });
});
