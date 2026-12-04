# The platform SDK

`@qordia/platform` adds to FDC3 what it leaves out: the desk's windows, and its user. `@qordia/react`
has hooks for FDC3 and windows. Every call is async, and needs only the runtime and npm. `pnpm reference`
builds the full reference into `docs/api`.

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
[manifest permissions](manifest.md) to open windows, and `windows.manage` to list, control and
hear of other apps'.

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
