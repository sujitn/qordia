import type { Messaging } from '@finos/fdc3-agent-proxy';
import type {
  AppIdentifier,
  DesktopAgent,
  IntentResolutionChoice,
  IntentResolver,
} from '@finos/fdc3-standard';
import type { Ipc } from '@qordia/protocol';

import { type AgentMessage, QordiaMessaging } from './messaging';

/**
 * Picks the app or instance to handle an intent when the desktop agent leaves the choice to the
 * user, or nothing when the user cancels.
 */
export type ChooseIntent = IntentResolver['chooseIntent'];

/** Builds the `window.fdc3` of one version of FDC3 over `messaging`. */
export type Api = (
  messaging: Messaging,
  chooseIntent: ChooseIntent,
) => DesktopAgent & { connect(): Promise<void> };

/** The window the desktop agent is installed in. */
export interface Target extends EventTarget {
  fdc3?: DesktopAgent;
  close(): void;
}

/**
 * Installs `api` as `window.fdc3` in `target`, the window of the app instance `identity`:
 * sets it at once, joins the desktop agent once `loaded` settles, then fires `fdc3Ready`. Calls
 * made before it joins wait for it. `window.close()`, which does nothing in a Tauri webview,
 * closes the window.
 *
 * The preload passes the page's `DOMContentLoaded` as `loaded`; ADR 0003 says why.
 */
export function install(
  target: Target,
  identity: AppIdentifier,
  ipc: Ipc,
  loaded: Promise<unknown>,
  api: Api,
): DesktopAgent {
  // The runtime sends nothing down the channel before `fdc3_connect` returns, which is after
  // this function has run.
  const channel = ipc.channel((message) => {
    messaging.receive(message as AgentMessage);
  });
  const connected = loaded.then(() => ipc.invoke('fdc3_connect', { channel }));
  const messaging = new QordiaMessaging(identity, (json) =>
    connected.then(() => ipc.invoke('fdc3_post', { message: json })),
  );
  const fdc3 = api(messaging, askUser(ipc));
  target.fdc3 = fdc3;
  target.close = () => {
    ipc.invoke('close_window').catch((error: unknown) => {
      console.error('Qordia: the window could not close', error);
    });
  };
  Promise.all([connected, fdc3.connect()]).then(
    () => target.dispatchEvent(new Event('fdc3Ready')),
    (error: unknown) => {
      console.error('Qordia: window.fdc3 could not connect to the desktop agent', error);
    },
  );
  return fdc3;
}

/** Asks the user, through the desk's intent resolver module, which app should handle an intent. */
export function askUser(ipc: Ipc): ChooseIntent {
  return async (appIntents, context) => {
    const args = { appIntents, context };
    const choice = await ipc.invoke<IntentResolutionChoice | null>('fdc3_choose_intent', args);
    return choice ?? undefined;
  };
}
