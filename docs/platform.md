# The platform SDK

`@qordia/platform` adds to FDC3 what it leaves out: the desk's windows. `@qordia/react` has hooks
for both. Every call is async, and needs only the runtime and npm. `pnpm reference`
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
  return <h1>{instrument?.name ?? 'Pick an instrument'}</h1>;
}
```

An app controls its own windows. It needs `apps.launch` in its
[manifest permissions](manifest.md) to open windows, and `windows.manage` to list, control and
hear of other apps'.

## Errors

A call that fails rejects with a `QordiaError`. Act on its `code`: `permission_denied` when the
manifest does not grant the call, and `unavailable` when the page is not in a Qordia window.

## Where windows are

Positions and sizes are in logical pixels. `close`, `move`, `resize` and `focus` resolve once the
window system has been asked, and it may refuse. Events tell when something has happened:
`app.launched`, `app.closed`, and `window.moved`, `.resized`, `.focused` and `.blurred`.

## Testing

`desk.connect('chart')` in [`@qordia/testing`](fdc3.md#testing-apps-without-the-runtime) gives the
same API, run by the real runtime.
