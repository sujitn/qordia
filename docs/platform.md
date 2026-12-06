# The platform SDK

`@qordia/platform` adds to FDC3 what it leaves out: the desk's windows, its user, state that apps keep,
workspaces and notifications. `@qordia/react` has hooks for FDC3 and windows. Every call is async, and needs only the
runtime and npm. `pnpm reference` builds the full reference into `docs/api`.

```ts
import { events, windows } from '@qordia/platform';

const { position, size } = await windows.current();
// Right beside this window.
await windows.open('ladder', { position: { x: position.x + size.width, y: position.y } });
await events.on('app.closed', ({ window }) => console.log(`${window.title} closed`));
```

```tsx
import { useFdc3Context } from '@qordia/react';

function Ticker() {
  const instrument = useFdc3Context('fdc3.instrument');
  return <h1>{instrument?.context.name ?? 'Pick an instrument'}</h1>;
}
```

An app controls its own windows. It needs `apps.launch` in its
[manifest permissions](manifest.md) to list the desk's apps (`windows.apps()`, as FDC3
`AppMetadata`) and open windows,
and `windows.manage` to list, control and hear of other apps'.

Each window says which user channel its app is on, as `channel`, or `null`, and its
`window.channelChanged` event tells when that changes. With `channels.manage`, an app or a module
puts any app's window on a user channel, or with `null` on none, as a channel picker does:

```ts
import { channels, windows } from '@qordia/platform';

const blotter = (await windows.list()).find((window) => window.appId === 'blotter');
if (blotter) await channels.join(blotter.instanceId, 'fdc3.channel.2');
```

The app hears of it as if it had joined the channel itself. A window still opening starts there.

## Who signed in

On a desk where [users sign in](manifest.md#sign-in), an app gets access tokens for the scopes its
manifest entry declares:

```ts
import { auth } from '@qordia/platform';

const token = await auth.getToken(['api://trading/trades.read']);
await fetch('https://trading.acme.example/trades', {
  headers: { authorization: `Bearer ${token}` },
});
await auth.onSignOut(() => saveDraft());
```

Ask for a token before each call. The runtime reuses and renews them.

## State

An app can keep any JSON on the desk, and hear when it changes:

```ts
import { state } from '@qordia/platform';

await state.set('zoom', 2);
// With the theme now, and each time it changes.
await state.subscribe('theme', applyTheme, { scope: 'user' });
```

The `scope` says who shares a key:

| Scope | Who shares it | Needs `state.shared` |
|---|---|---|
| `app` (default) | This app, for this user | no |
| `user` | Every app of this user | yes |
| `team` | Everyone on the desk's state service. Read-only | yes |
| `machine` | Everyone who signs in to the desk with this computer account. It never leaves the computer | yes |

With a [state service](manifest.md#layouts-and-state), state in the `app` and `user` scopes follows the
user to their other computers. If two of them change a key while apart, the later change wins. To keep
a value on this computer, set it with `sensitive: true`.

An app has at most 64 keys of its own, and a value is at most 64 KiB of JSON.

## Workspaces

The desk saves its windows while it runs and when the user quits, and opens with them the next time.
An app can keep something for each of its windows:

```ts
import { app } from '@qordia/platform';

render(await app.getSavedState());
await app.onSaveState(() => ({ scroll: window.scrollY }));
```

An app with the `workspaces.manage` permission also saves the desk under a name, and brings it back:

```ts
import { workspaces } from '@qordia/platform';

await workspaces.save('Morning');
await workspaces.restore('Morning');
```

That closes every window, and opens those of the workspace where they were, with their channels, what
those held, and their state. No other app opens until then: `windows.open` fails with `conflict`.

## Notifications

Any app may show the user a notification, of 64 KiB at most:

```ts
import { notifications } from '@qordia/platform';

await notifications.create({
  title: 'Order filled',
  body: '100 AAPL at 189.20',
  context: { type: 'fdc3.instrument', id: { ticker: 'AAPL' } },
  actions: [{ title: 'Open ticket', intent: 'StartTrade' }],
  metadata: { traceId: 'order-7' },
});
```

Each of its buttons, four at most, raises its FDC3 intent with the notification's `context`,
unless it has its own, and with `metadata` as the intent's `AppProvidableContextMetadata`. A
`context` needs a `type`. The desk's modules may add buttons for the context's type. The desk's
notification center shows it. On a desk without one, or if the center does not take it within ten
seconds, the operating system shows it without buttons, titled with the app's name: five in ten
seconds at most, and while the desk is locked only that the app sent one.

## Errors

A call that fails rejects with a `QordiaError`. Act on its `code`: `permission_denied` when the
manifest does not grant the call, `unauthenticated` when the user must sign in (again), and
`unavailable` when the page is not in a Qordia window, or the sign-in provider cannot be reached.

## Where windows are

Positions and sizes are in logical pixels. `close`, `move`, `resize` and `focus` resolve once the
window system has been asked, and it may refuse. Events tell when something has happened:
`app.launched`, `app.closed`, and `window.moved`, `.resized`, `.focused` and `.blurred`.

## Testing

`desk.connect('chart')` in [`@qordia/testing`](fdc3.md#testing-apps-without-the-runtime) gives the
same API, run by the real runtime. If the manifest has `auth`, the user `alice` has signed in.
