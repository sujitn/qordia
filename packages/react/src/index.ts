/**
 * React hooks for FDC3 and Qordia windows. Each gives `null` until the runtime has answered, and
 * outside a Qordia window.
 *
 * @packageDocumentation
 */
import type {
  Channel,
  ContextWithMetadata,
  FDC3ChannelChangedEvent,
  IntentHandler,
  Listener,
} from '@finos/fdc3-standard';
import { type WindowInfo, windows } from '@qordia/platform';
import { type DependencyList, useEffect, useRef, useState } from 'react';

import { agent } from './agent';

/**
 * The latest context of `type` the window has been sent, such as on its user channel, and who sent
 * it when. Clearing the channel leaves it as it is.
 */
export function useFdc3Context(type: string): ContextWithMetadata | null {
  const [latest, setLatest] = useState<ContextWithMetadata | null>(null);
  useListener(
    async () =>
      (await agent()).addContextListener(type, (context, metadata) => {
        setLatest({ context, metadata });
      }),
    [type],
  );
  return latest?.context.type === type ? latest : null;
}

/**
 * Clears the context of one type on the window's user channel, or all of them. Without a user
 * channel there is nothing to clear.
 */
export function useClearContext(): (contextType?: string) => Promise<void> {
  return clearContext;
}

async function clearContext(contextType?: string): Promise<void> {
  const channel = await (await agent()).getCurrentChannel();
  await channel?.clearContext(contextType);
}

/** Handles `intent` with the `handler` of the latest render, while mounted. */
export function useIntentListener(intent: string, handler: IntentHandler): void {
  const latest = useRef(handler);
  useEffect(() => {
    latest.current = handler;
  });
  useListener(async () => {
    // FDC3 refuses a second listener for an intent, so the one of the last render must have gone.
    await unsubscribed;
    const fdc3 = await agent();
    return fdc3.addIntentListener(intent, (context, metadata) => latest.current(context, metadata));
  }, [intent]);
}

/** The user channel the window is on. */
export function useUserChannel(): Channel | null {
  const [channel, setChannel] = useState<Channel | null>();
  useListener(async () => {
    const fdc3 = await agent();
    const channels = await fdc3.getUserChannels();
    const listener = await fdc3.addEventListener('userChannelChanged', (event) => {
      const { currentChannelId } = (event as FDC3ChannelChangedEvent).details;
      // `getCurrentChannel()` still gives the channel before the change here.
      setChannel(channels.find(({ id }) => id === currentChannelId) ?? null);
    });
    const current = await fdc3.getCurrentChannel();
    setChannel((changed) => (changed === undefined ? current : changed));
    return listener;
  }, []);
  return channel ?? null;
}

/** The window this page is in, as it is now. */
export function useWindow(): WindowInfo | null {
  const [info, setInfo] = useState<WindowInfo | null>(null);
  useListener(async () => {
    const { instanceId } = await windows.current();
    const listener = await windows.onEvent(instanceId, (event) => {
      setInfo(event.window);
    });
    // What changed before the handler was in place.
    const current = await windows.current();
    setInfo((seen) => seen ?? current);
    return listener;
  }, []);
  return info;
}

/** Settles once the listeners of everything unmounted so far have gone. */
let unsubscribed: Promise<unknown> = Promise.resolve();

/**
 * Subscribes while mounted. Unsubscribes even when the subscription comes after unmounting.
 *
 * StrictMode mounts, unmounts and mounts again at once. The first mount waits a microtask, so it
 * never subscribes: the runtime could otherwise deliver an intent to it that nobody handles.
 */
function useListener(subscribe: () => Promise<Listener>, deps: DependencyList): void {
  useEffect(() => {
    let unmounted = false;
    const subscribed = Promise.resolve()
      .then(() => (unmounted ? undefined : subscribe()))
      .catch(report);
    return () => {
      unmounted = true;
      const gone = subscribed.then((listener) => listener?.unsubscribe()).catch(report);
      const before = unsubscribed;
      unsubscribed = gone.then(() => before);
    };
  }, deps);
}

function report(error: unknown): undefined {
  console.error('Qordia: a hook could not follow the runtime', error);
}
