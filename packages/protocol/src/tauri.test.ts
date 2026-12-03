import { afterEach, describe, expect, it, vi } from 'vitest';

import { tauri } from './tauri';

/** A webview whose runtime answers every call with `answer`. */
function webview(answer: () => Promise<unknown>) {
  const invoke = vi.fn(answer);
  const transformCallback = (): number => 7;
  vi.stubGlobal('window', { __TAURI_INTERNALS__: { invoke, transformCallback } });
  return invoke;
}

describe('tauri', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('calls the commands of the qordia plugin', async () => {
    const invoke = webview(() => Promise.resolve(['chart']));

    await expect(tauri.invoke('list_apps', { all: true })).resolves.toEqual(['chart']);
    expect(invoke.mock.calls[0]?.slice(0, 2)).toEqual(['plugin:qordia|list_apps', { all: true }]);
  });

  it.each([
    ['qordia.launch_app not allowed on window "app:blotter:1"', 'permission_denied'],
    ['invalid args `channel` for command `watch_events`: missing', 'invalid_input'],
    ['state not managed for command `watch_events`', 'internal'],
    [{ code: 'not_found', message: 'no such window' }, 'not_found'],
  ])('rejects with a QordiaError for %j', async (refusal, code) => {
    // Tauri rejects with what the command returned, which is no Error.
    // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
    webview(() => Promise.reject(refusal));

    await expect(tauri.invoke('launch_app')).rejects.toMatchObject({ name: 'QordiaError', code });
  });

  it('makes a channel to pass to a command', () => {
    webview(() => Promise.resolve());

    expect(JSON.stringify(tauri.channel(() => undefined))).toBe('"__CHANNEL__:7"');
  });
});
