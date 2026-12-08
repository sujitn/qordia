# FDC3 3.0 in Qordia

Qordia's desktop agent is a standard [FDC3 3.0](https://fdc3.finos.org/docs/3.0/api/spec)
desktop agent. FDC3 3.0 apps run unchanged, and so do 2.x apps that call nothing
[3.0 removed](#coming-from-fdc3-2x). Apps broadcast and listen on user, app and private channels,
open apps, and raise and handle intents. The apps a desk has, and the intents each handles, come
from its manifest (see [the desk manifest](manifest.md)).

## `window.fdc3` in every app window

The runtime puts `window.fdc3` in every app window before the app's own scripts run. Apps
install nothing. It is there at once. It joins the desktop agent once the page's DOM has
loaded, once its blocking, deferred and module scripts have run (see ADR 0003 for why), and
calls made before then wait for it. Then the window gets the standard `fdc3Ready` event. Code
written for any FDC3 desktop agent can wait for `window.fdc3` the standard way:

```js
const fdc3 =
  window.fdc3 ??
  (await new Promise((resolve) => {
    window.addEventListener('fdc3Ready', () => resolve(window.fdc3), { once: true });
  }));
```

When more than one app or window can handle a raised intent, the desk's intent resolver
[module](modules.md) asks the user. It lists a new window of each app whose manifest entry
declares the intent, and each open window listening for it, under the names in the manifest, with
each open window's number, user channel and whether it is in use. A raise with `newInstance: true`
lists only new windows, and one with `false` only open ones. Cancelling rejects the raise with
`UserCancelledResolution`, and so does a desk without a resolver, such as one with
`"modules": []`.

An app opened with `fdc3.open` has 30 seconds to join the desktop agent, or the opener's call fails
with `ApiTimeout`. If it is opened with a context, it must also listen for that type by then, or the
call fails with `AppTimeout`.

`fdc3.close()` and `window.close()` both close the app's window.

The examples show it end to end: `pnpm dev` opens a blotter and a chart. Clicking a trade in
the blotter broadcasts its instrument on user channel 1, and the chart redraws. A trade's Chart
button raises `ViewChart`, which the chart and the price ladder both handle.

## Who sent a context

Every context and intent handler gets the context's metadata as its second argument:

```js
await fdc3.addContextListener('fdc3.instrument', (instrument, { source, timestamp, traceId }) => {
  console.log(`${source.appId} sent ${instrument.id.ticker} at ${timestamp.toLocaleTimeString()}`);
});
```

Qordia sets `source` and `timestamp` itself, so an app cannot pretend to be another. The sender may
add a `traceId`, `signature`, `antiReplay` and `custom` data, as the last argument of `broadcast`,
`open`, `raiseIntent` and `raiseIntentForContext`. Qordia passes them on unchanged, and does not
check signatures. A context and what its sender adds may be 1 MiB together.

## Coming from FDC3 2.x

These calls are gone:

| Removed | Use |
|---|---|
| `getSystemChannels()`, `joinChannel(id)` | `getUserChannels()`, `joinUserChannel(id)` |
| `addContextListener(handler)` | `addContextListener(null, handler)` |
| `open('Chart')`, and an app's name as the target of a raised intent | `open({ appId: 'chart' })` |
| `onAddContextListener`, `onUnsubscribe` and `onDisconnect` on private channels | `addEventListener('addContextListener', handler)`, and so on |
| `import { broadcast } from '@finos/fdc3'`, and the like | `fdc3.broadcast` |

These behave differently:

- An app may listen only once for an intent, unless each listener names its own context types with
  `addIntentListenerWithContext`. Another listener fails with `IntentListenerConflict`.
- `open` fails for an app that never joins the desktop agent, even without a context.

These are new:

- `channel.clearContext(type)` forgets the channel's context of that type, or of every type. Apps
  hear of it with `channel.addEventListener('contextCleared', handler)`.
- `addContextListener` takes a list of up to 32 context types.
- `raiseIntent` and `raiseIntentForContext` take `newInstance`: `true` for a new window, `false` for
  one already open.
- `channel.getCurrentContextWithMetadata()` and `resolution.getResultMetadata()`.

## Testing apps without the runtime

`@qordia/testing` runs apps against the real runtime, compiled to WebAssembly, in Vitest, Jest or a
browser test runner. Nothing needs the desktop shell or Rust.

```ts
import { createDesk } from '@qordia/testing';

const desk = await createDesk(manifest, {
  onLaunch: async (appId, { fdc3 }) => {
    await fdc3.addIntentListener('ViewChart', showChart);
  },
  chooseIntent: ([options]) => Promise.resolve({ intent: 'ViewChart', appId: options.apps[0] }),
});
const { fdc3 } = await desk.connect('blotter');
await fdc3.raiseIntent('ViewChart', { type: 'fdc3.instrument', id: { ticker: 'AAPL' } });
```

- `createDesk(manifest, options)` takes the desk manifest (`qordia.json`).
- `desk.connect(appId)` opens a window of that app and returns what its page gets: `fdc3`,
  already connected, and the [platform API](platform.md) (`windows`, `events` and `app`).
- `install()` on it makes the test's page that app's page, so components under test find
  `window.fdc3` and `@qordia/platform`.
- `onLaunch(appId, app)` is called for each instance the agent starts itself, such as for
  `fdc3.open` or a raised intent, so the test can add the listeners the real app would.
- `fdc3.close()` closes the app's window, but the test's page stays, so do not wait for the call: as
  FDC3 says, nothing answers it.
- `chooseIntent(appIntents, context)` picks the app or instance when the agent leaves the
  choice to the user, as the desk's intent resolver does. It returns the `{ intent, appId }` to
  raise at, or nothing when the user cancels. Without it the resolver in `modules` asks, and on a
  desk without one a raise that needs the user rejects with `UserCancelledResolution`.
- `modules` runs [modules](modules.md#testing) on the desk, each from its manifest and its
  definition.
- `desk.systemNotifications` lists the `{ title, body }` of each
  [notification](platform.md#notifications) the operating system showed, as the shell would: on a
  desk without a notification center, or once one has waited ten seconds for the center.

## A desktop agent over another transport

`@qordia/sdk-fdc3` builds the `DesktopAgent` an app sees. It is the FINOS reference proxy over
the FDC3 Desktop Agent Communication Protocol, so any transport that carries those messages
can reach the desktop agent.

- `new QordiaMessaging(identity, send)` carries the protocol for the app instance `identity`.
  It hands each message to `send` as JSON, in the order the app made its calls, and takes the
  agent's messages through `receive(message)`.
- `createDesktopAgent(messaging, chooseIntent)` returns the `DesktopAgent`. Call `connect()` on
  it before use. `chooseIntent` is asked when the user must pick the app for an intent.

## The runtime's IPC

`@qordia/protocol` is the only package that talks to the runtime's IPC. The runtime's preload
gives each app page its `connection`, so apps bundle no Tauri code (see ADR 0004). Use
[`@qordia/platform`](platform.md) over it.

`@tauri-apps/api` is pinned to the minor version of the `tauri` crate the runtime is built
with. Upgrade the two together.
