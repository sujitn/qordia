import {
  DefaultAppSupport,
  DefaultChannelSupport,
  DefaultHeartbeatSupport,
  DefaultIntentSupport,
  DesktopAgentProxy,
  type Messaging,
} from '@finos/fdc3-agent-proxy';
import { type ChannelSelector, type IntentResolver, LogLevel } from '@finos/fdc3-standard';

/**
 * Picks the app or instance to handle an intent when the desktop agent leaves the choice to the
 * user, or nothing when the user cancels.
 */
export type ChooseIntent = IntentResolver['chooseIntent'];

/** How long a request may wait for its answer. */
const EXCHANGE_TIMEOUT_MS = 10_000;
/** How long `open` and `raiseIntent` may wait, since they may start an app. */
const APP_LAUNCH_TIMEOUT_MS = 45_000;

/** Qordia shows the user channel in its own window chrome, not inside the app. */
const NO_CHANNEL_SELECTOR: ChannelSelector = {
  connect: () => Promise.resolve(),
  disconnect: () => Promise.resolve(),
  updateChannel: () => Promise.resolve(),
  setChannelChangeCallback: () => undefined,
};

/**
 * A standard FDC3 3.0 `DesktopAgent`: the FINOS reference proxy over `messaging`, which asks
 * `chooseIntent` when the user must pick the app for an intent. Call `connect()` on it before
 * use.
 */
export function createDesktopAgent(
  messaging: Messaging,
  chooseIntent: ChooseIntent,
): DesktopAgentProxy {
  const resolver: IntentResolver = {
    connect: () => Promise.resolve(),
    disconnect: () => Promise.resolve(),
    chooseIntent,
  };
  const heartbeat = new DefaultHeartbeatSupport(messaging);
  const channels = new DefaultChannelSupport(messaging, NO_CHANNEL_SELECTOR, EXCHANGE_TIMEOUT_MS);
  const intents = new DefaultIntentSupport(
    messaging,
    resolver,
    EXCHANGE_TIMEOUT_MS,
    APP_LAUNCH_TIMEOUT_MS,
  );
  const apps = new DefaultAppSupport(messaging, EXCHANGE_TIMEOUT_MS, APP_LAUNCH_TIMEOUT_MS);
  const connectables = [heartbeat, channels, resolver, NO_CHANNEL_SELECTOR];
  // The proxy's own default is meant to be WARN but is set where it has no effect (3.0.0).
  return new DesktopAgentProxy(heartbeat, channels, intents, apps, connectables, LogLevel.WARN);
}
