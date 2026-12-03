# FDC3 in Qordia

Qordia's desktop agent is a standard [FDC3 2.2](https://fdc3.finos.org/docs/2.2/api/spec)
desktop agent. Apps written for FDC3 run unchanged: they broadcast and listen on user, app and
private channels, open apps, and raise and handle intents. The apps a desk has, and the intents
each handles, come from its manifest (see [the desk manifest](manifest.md)).

## `window.fdc3` in every app window

The runtime puts `window.fdc3` in every app window before the app's own scripts run. Apps
install nothing. It is there at once. It joins the desktop agent once the page's DOM has
loaded, once its blocking, deferred and module scripts have run (see ADR 0003 for why), and
calls made before then wait for it. Then the window gets the standard `fdc3Ready` event. An app opened with
`fdc3.open` must load within 30 seconds, or the opener's call fails with `AppTimeout`. Code
written for any FDC3 desktop agent can wait for `window.fdc3` the standard way:

```js
const fdc3 =
  window.fdc3 ??
  (await new Promise((resolve) => {
    window.addEventListener('fdc3Ready', () => resolve(window.fdc3), { once: true });
  }));
```

When more than one app or window can handle a raised intent, the runtime asks the user in its
resolver window. It lists a new window of each app whose manifest entry declares the intent,
and each open window listening for it, under the names in the manifest. Cancelling rejects the
raise with `UserCancelledResolution`.

`window.close()` closes the app's window, as in a browser.

The examples show it end to end: `pnpm dev` opens a blotter and a chart. Clicking a trade in
the blotter broadcasts its instrument on user channel 1, and the chart redraws. A trade's Chart
button raises `ViewChart`, which the chart and the price ladder both handle.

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
- `chooseIntent(appIntents, context)` picks the app or instance when the agent leaves the
  choice to the user, as the runtime's resolver window does. It returns the
  `{ intent, appId }` to raise at, or nothing when the user cancels. Without it the user
  cancels every choice, so a raise that needs one rejects with `UserCancelledResolution`.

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
