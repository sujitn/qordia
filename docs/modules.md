# Writing a module

A module is code the desk runs in a window of its own, with the permissions its manifest asks for.
The desk's dock, launcher, notification center and intent resolver are modules, and a company adds
its own the same way. A module is a folder with a `qordia-module.json` and a prebuilt ES module
script, shipped as an npm package, a folder next to the desk's manifest, or a folder at a URL. The
desk lists it in its [`modules`](manifest.md#modules). Nothing needs Rust.

```json
{
  "$schema": "https://qordia.dev/schemas/module-manifest.v1.json",
  "id": "acme.channel-log",
  "version": "1.0.0",
  "engine": "*",
  "title": "Channel log",
  "main": "dist/index.js",
  "permissions": ["windows.manage"],
  "window": { "width": 480, "height": 360, "alwaysOnTop": true }
}
```

```ts
import { defineModule } from '@qordia/module';

export default defineModule({
  async activate({ fdc3, window, events }) {
    await fdc3.joinUserChannel('fdc3.channel.1');
    await fdc3.addContextListener(null, (context) => log(context));
    await events.on('app.closed', ({ window: closed }) => log(`${closed.title} closed`));
    await window.show();
  },
  deactivate() {
    flushLog();
  },
});
```

## The manifest

- `id`: lowercase letters and digits, with `.` and `-` inside. FDC3 knows the module by it, as its
  `appId`, and no app or other module of the desk may have it.
- `version`: the module's version, such as `1.2.0`.
- `engine`: the runtime versions it works with, as a range such as `^0.4.0`. A desk whose runtime
  is outside it leaves the module out, and logs why.
- `title`, and `description`: for people.
- `main`: the script, in the module's folder. It runs as a `<script type="module">` on a page of
  its own, at an origin of its own.
- `permissions`: what the module may use, from the same list as apps', plus four for modules only
  (see [the manifest](manifest.md#modules)). The desk may give it fewer.
- `window`: the size and look of its window: `width`, `height`, `resizable`, `frame`,
  `alwaysOnTop`, `taskbar`, and `focusable`, which a window for toasts turns off so a click on it
  leaves the keyboard with the app the user works in.
- `contributes`: what the module adds to the desk, such as `commands` and `dockItems` (see
  [below](#commands-and-dock-items)), `settings` (see [below](#settings)),
  `notificationActions` (see [below](#showing-notifications)) and `interceptors` (see
  [below](#intercepting-broadcasts)). Each id starts with the module's id and a `.`.

## Its window

The module's window opens hidden when someone signs in, or as the desk starts if it has no
sign-in, and the module's code runs then. It shows when the module calls `window.show()`, and
on Windows takes the keyboard only with `show({ focus: true })`; elsewhere, for now, showing it
does. It hides while the desk is locked, and
closes a second after the user signs out. `window.close()`, and the
user closing it, hide it. The window stays on the module's own page.

`window.monitors()` lists the monitors, the primary one first: `area` is all of one and `work`
what the taskbar leaves, with its `dpi`. They are in logical pixels at the scale of the module's
window, which is how `window.setBounds({ position, size })` reads a position, so ask again once the
window has moved to a monitor that scales differently. `setBounds` moves the window's top left
corner, resizes its content, or both, rounding to whole pixels. A module's window without a frame
has no shadow, so its content starts at its corner, and may be as small as 32 by 32, so a bar or a
one-line toast fits; an app's window is at least 200 by 150.

`window.place(where)` does both: it moves the window where `where(monitors)` says, then sets its
bounds where `where` says with the monitors as they are then. This puts a 360 by 200 window in the
middle of the primary monitor:

```ts
await window.place(([primary]) => {
  const { x, y, width, height } = primary.work;
  const size = { width: 360, height: 200 };
  return { position: { x: x + (width - 360) / 2, y: y + (height - 200) / 2 }, size };
});
```

`window.reserveEdge({ edge, thickness })`, with the `screen.reserve` permission, keeps a strip
along `edge` (`left`, `top`, `right` or `bottom`) of the primary monitor, `thickness` logical
pixels deep and at most 400, for the window while it shows, and puts the window there. Windows
then leave the strip out of every program's work area, so other windows maximise beside it, as
beside the taskbar. On some displays the system does not fit a window maximised before the strip
appears: the desk fits its own two seconds later, and another program's stays with its top under
the strip until the user restores and maximises it again ([ADR 0010](adr/0010-native-calls.md)). If the window moves in the two seconds after it
claims its strip, as the system may move it, the desk puts it back, up to three times. The desk
gives the strip back while the window hides, and as it closes or its page reloads;
`reserveEdge(null)` gives it back for good. It resolves with whether the desk keeps strips at all,
which only Windows does, so elsewhere place the window yourself:

```ts
const kept = await window.reserveEdge({ edge: 'left', thickness: 52 });
if (!kept) {
  await window.place(([primary]) => {
    const { x, y, height } = primary.work;
    return { position: { x, y }, size: { width: 52, height } };
  });
}
```

When the screen, the taskbar or another app bar changes, or Explorer restarts, the desk keeps the
strip again once the monitors settle, and puts the window there. If the shell refuses the strip, as
when Explorer is not running, the window lies along the edge over other windows until the shell
grants one.

`window.onMonitorsChange(changed)` calls `changed` each time what `monitors()` answers changes and
settles, within about a second, on every system: a monitor comes or goes, the resolution, the
taskbar, another app bar or a strip a module keeps changes, or a bar moves to another edge. A strip
the desk keeps again after a change may change the work area once more, which modules hear too. It
does not call `changed` for the monitors as the module starts, so place the window then, and again
from `changed`. The event is `monitors.changed`, and every module's pages hear it.

## Its context

`defineModule(definition)` runs `definition.activate(context)` once, as the window loads, and
`definition.deactivate()` once, when the user signs out or the page goes away. Outside a module's
window, such as in a test, it only returns `definition`. The context has:

- `module`: the module's `id`, `version` and `title`, and the `permissions` it was
  [granted](manifest.md#modules).
- `fdc3`: the module's own `window.fdc3`.
- `window`: `show({ focus })`, `hide()`, `setBounds()`, `monitors()`, `place()`,
  `onMonitorsChange()` and `reserveEdge()`, for its own window.
- `windows`, `events` and `workspaces`: as in [`@qordia/platform`](platform.md), for app windows.
  Opening one needs `apps.launch`, controlling any app's needs `windows.manage`, and workspaces
  need `workspaces.manage`.
- `channels`: `join(instanceId, channelId)`, which needs `channels.manage`, as in
  [`@qordia/platform`](platform.md).
- `auth`: `getSession()`, the session now, or `null` on a desk users do not sign in to;
  `signOut()`, which needs `auth.signOut`; and `onSessionChange(handler)`.
- `intents`: `onChoose(handler)`, which needs `intents.resolve`, makes the module the desk's
  intent resolver: see [below](#resolving-intents).
- `notifications`: see [below](#showing-notifications).
- `commands` and `dock`: see [below](#commands-and-dock-items).
- `settings`: see [below](#settings).
- `interceptors`: `handle(id, handler)`, which needs `broadcasts.intercept`: see
  [below](#intercepting-broadcasts).
- `inspector`: `snapshot()`, which needs `desk.inspect`, on a desk started with `--dev`: see
  [below](#inspecting-the-desk).

A module gets no access tokens and nothing of the user, and keeps nothing but the user's values of
its settings. Every call rejects
with a `QordiaError`. One the module lacks a permission for rejects with `permission_denied`, whose
message names the permission and the file to add it to: the module's `qordia-module.json`, or the
desk's `qordia.json` when the desk's entry for the module leaves it out.

## Resolving intents

The module granted `intents.resolve` first asks the user each choice the desktop agent leaves to
them:

```ts
await intents.onChoose(async ({ requester, context, choices }, cancelled) => {
  // Show the choices; resolve with the index of the user's pick, or null when they cancel.
});
```

Each choice names its intent and app, and its open window, if any: its `ordinal` among the app's
windows, its user `channel` and whether it is `focused`. `cancelled` aborts once the choice no
longer waits: the app that raised it closed, reloaded or raised another, the user closed the
module's window, or the module unsubscribed. A choice raised before any resolver listens waits up to ten seconds for one.
Qordia's own resolver, `@qordia/intent-resolver`, is such a module.

## Showing notifications

`ctx.notifications.create` shows a notification, as in [`@qordia/platform`](platform.md#notifications).
The module granted `notifications.manage` first is the desk's notification center: it is given each
notification the desk's apps and modules create, to show the user.

```ts
await notifications.onCreated(({ app, title, body, context, actions, metadata }) => {
  // Show it; a button raises its intent with its context, or the notification's, and metadata.
});
```

`actions` are the buttons the notification asked for, then those that modules contribute in
`notificationActions` for its context's type. Until the center listens, each notification waits
up to ten seconds, and sixteen at most, before the operating system shows it.

`notifications.showOnSystem(notification)` has the operating system show a notification, such as
one the center was given, without its buttons and under the sender's name it gives, or only that
name while the desk is locked. It
resolves with whether the system shows it, as it shows five in ten seconds at most. The center
chooses that text, so `notifications.manage` lets a module put any text, under any sender's name,
in a system notification: grant it only to a module you trust as much as the desk.

Qordia's own center, `@qordia/notification-center`, shows up to three in the corner of the primary
monitor, and moves them there again once the monitors change and settle, which, like a change of
scale, does not show the window again once the user has closed it. A button raises its intent with
the notification's metadata, so the handler's `metadata.source` is the center module, and its
`traceId` and `custom` are the notification's. Its dock item and its command
`qordia.notification-center.history` show the history panel: the session's last fifty notifications,
less those the user closed or acted on. The panel takes the keyboard, and closes with Escape or once
the user goes to another window. Its settings:

| Setting | Values | Default | What it does |
|---|---|---|---|
| `durationSeconds` | 1 to 3600 | 8 | How long each notification shows in the corner. |
| `toasts` | `desk`, `os` | `desk` | Where new notifications show. With `os`, the operating system shows them, and the corner the ones it cannot. The history keeps them either way. |

## Commands and dock items

A module contributes commands, which people run, and dock items, buttons that run a command:

```json
"contributes": {
  "commands": [{ "id": "acme.audit.show", "title": "Show audit log", "hotkey": "Ctrl+Shift+A" }],
  "dockItems": [{ "id": "acme.audit.dock", "title": "Audit", "icon": "icon.svg",
    "command": "acme.audit.show" }]
}
```

The module handles its own commands, and any module runs any command:

```ts
await commands.handle('acme.audit.show', () => window.show({ focus: true }));
await commands.execute('acme.audit.show'); // From a dock, say.
```

`execute` resolves once the command's module is told, and rejects with `unavailable` when it does
not handle the command now, as before its page has loaded. Nothing runs while the desk is locked.
A command with `"tray": true` is in the desk's tray menu, in the desk's order, above Sign out and
Quit. The first is the desk's [home](manifest.md#modules). Picked while nobody is signed in, one
shows the sign-in page instead.

A command's `hotkey` runs it while someone is signed in and one of the desk's windows has the
keyboard. Only then does the desk take the key from the system, and it gives the key back a tenth
of a second after the keyboard goes to another program, where the key then does what it always
does. Inside the desk the key is the command's, so the apps in its windows do not get it: where
people need Ctrl+Space to switch their input method or for an editor's completion, the desk gives
the command another key (`modules[].hotkeys` in its manifest). A key the system refuses, as when
another program or desk has it, is logged once, and the desk asks for it again for two seconds and
each time it gets the keyboard. macOS has no F21 to F24, and on Linux without X11 there are no
hotkeys.

`commands.list()` gives every module's commands, and `dock.items()` the dock items, lowest `order`
first, for a dock to show. An item's `icon` is an SVG, PNG, WebP or ICO file of at most 64 KiB,
which the desk reads as it loads the module and gives as a `data:` URL; an icon it cannot read is
left out and logged. The test desk reads no icons.

## Settings

A module declares its settings, each a `string`, `number`, `integer` or `boolean` with a
`default`, and for people a `title` and `description`. `enum`, `minimum` and `maximum` limit the
values it takes. A name starts with a letter or digit and has at most 64 letters, digits, `.`, `-`
and `_`:

```json
"contributes": {
  "settings": {
    "seconds": { "type": "integer", "default": 8, "minimum": 1, "title": "Seconds shown" }
  }
}
```

The desk may set its own value in its entry for the module (see
[the manifest](manifest.md#modules)), and each user may set theirs:

```ts
const seconds = await settings.get<number>('seconds'); // The user's, the desk's or the default.
await settings.set('seconds', 12); // Rejects with `invalid_input` for a value it does not allow.
await settings.set('seconds', null); // The desk's value again.
await settings.onChange('seconds', (value) => restart(value));
```

A user's values are theirs alone, and follow them to other computers through the desk's state
service. `onChange` hears of each new value, also one set on another computer. A module reads
and sets only its own settings, and only while someone may use the desk.

## Intercepting broadcasts

A module granted `broadcasts.intercept` may see each context an app broadcasts before any app gets
it, and stop it. It names each interceptor in its manifest, with an `order` that puts lower ones
first:

```json
"contributes": {
  "interceptors": [{ "id": "acme.audit-log.broadcasts", "on": "fdc3.broadcast", "order": 100 }]
}
```

and handles it on its page:

```ts
await interceptors.handle('acme.audit-log.broadcasts', ({ source, channelId, context }) => {
  log(source.appId, channelId, context.type);
  return { action: 'pass' }; // or { action: 'block', reason: 'not during the close' }
});
```

While a handler listens, the desk holds each app's broadcast until the interceptors that listen
have answered, lowest `order` first. A context goes on unchanged, with its metadata, as FDC3
requires; one blocked reaches no app, and the app that sent it gets `AccessDenied`. The app's later
requests wait behind its held broadcast, so it is answered in the order it asked, and a broadcast
held when its app closes or loads again reaches nobody.

Each interceptor has one second to answer. A broadcast has three seconds from when its app sent
it, so one that waited behind the app's earlier broadcasts may go on before every interceptor is
asked: an interceptor that blocks should answer fast. A handler that throws, runs out of time or
whose page goes lets the broadcast through. After three timeouts in a row, an interceptor is no
longer asked until the module handles it again, as its page does when it loads again. When a page
handles one interceptor more than once, the first answer counts. A desk runs at most eight
interceptors on a broadcast.

[`examples/modules/audit-log`](../examples/modules/audit-log) is such a module: it logs each
broadcast and lets it through, and `pnpm dev:audit` runs it on a desk.

## Inspecting the desk

On a desk started with `--dev`, `ctx.inspector.snapshot()` answers a module granted `desk.inspect`
with what the desk is doing:

- `windows`: the open app windows, as `windows.list()` gives them;
- `modules`: the modules the desk loaded, each with the permissions it was granted, its window's
  instance and whether it shows, and `leftOut`: why each one it could not load was left out;
- `channels`: the user channels, then the app and private channels, each with the latest context
  of each type on it and that context's metadata. The contexts in one snapshot add up to 1 MiB
  at most: past that, a context is `null`, with its type and size kept, and its metadata keeps
  only what the desk gave it, as what its app said about it counts towards its size;
- `instances`: each app and module instance connected to FDC3, with its user channel and its
  context, intent and event listeners;
- `activity`: the last 64 things that happened, oldest first: each FDC3 message an instance sent
  (its type, and its intent, context types and channel), with why the desk refused it if it did;
  connections and their ends, and each reload as a new connection; user channels set for an
  instance; events, with whom they went to; each broadcast an interceptor blocked, each
  interceptor that did not answer in time, and those not asked before a broadcast's time ran out;
  and each module reloaded because it changed. The same
  thing again only counts on its entry, so a window dragged across the screen takes one. A new
  session starts with none, and the desk notes nothing without `--dev`.

On any other desk it rejects with `permission_denied`, as no manifest grants what only a
developer's desk allows, and while nobody is signed in it rejects with `unauthenticated`.

## Its look

`@qordia/ui-kit` gives Qordia's own modules their look and controls, and any module or app may use
it:
- `adoptKit(css)` styles the page, then adds the page's own `css`, if any.
- `pickList(items, label, onPick)` is a list to pick one item from, by mouse or keyboard.
- `toast({ from, title, body, actions }, onClose)` is a notification's card.
- `button(text, className, onClick)` is a button. The class `q-flat` gives it no border, and a
  background on hover and focus.
- `closeButton(onClose)` is a ×, named Close for screen readers.
- `serially(task, onError)` answers a function that runs `task` once at a time, and once more for
  the calls made while it ran, as when a page redraws after each event.
- `onScaleChange(changed)` calls `changed` when the page's scale changes, as when its window moves
  to another monitor.
- `failures(who)` answers how to log what `who` could not do: `failures('the dock')('hide')` is an
  error handler that logs "Qordia: the dock could not hide" and the error.

Its colours, font and corners follow the system unless the page sets the `--q-*` CSS variables,
such as `--q-accent`.

## Qordia's own modules

The runtime comes with Qordia's own modules, so a desk lists `@qordia/launcher`,
`@qordia/intent-resolver`, `@qordia/notification-center`, `@qordia/dock` or `@qordia/inspector`
with nothing installed. A package of the same name
in a `node_modules` folder above the desk's manifest comes first. A desk that lists the modules it
wants and leaves one out runs without it; none of them needs another. Only the inspector comes
unlisted, on a desk started with `--dev`.

`@qordia/dock` is a bar along an edge of the primary monitor, over other windows. It has a tile for
each of the desk's apps, which opens a window of it, then each open app window, which it brings to
the front, with a swatch of its user channel. Pressing the swatch shows the channels to put the
window on, and Escape hides them. Then come the desk's dock items, and last, on a desk users sign in
to, a power tile if the dock is granted `auth.signOut`. Pressing it shows a Sign out button, which
signs the user out; Escape, pressing the tile again, or going to another window hides it. Its
`position` setting is `left` (the default), `top` or `bottom`. With its `reserve` setting `true`,
and `screen.reserve` granted, it keeps its edge on Windows, so windows maximise beside it:

```json
{ "source": "@qordia/dock", "settings": { "position": "top", "reserve": true } }
```

A dock that keeps no edge places itself again, shown or not, once the monitors change and settle,
within about a second: a monitor comes or goes, the resolution, the taskbar or another app bar
changes, or a bar moves to another edge. On Windows it also does so at once as the screen or its
work area changes size. The desk moves a dock that keeps its edge. It shows an app's first icon, or
the first letter of its title when it has none or it does not load. It has no taskbar button: its
command `qordia.dock.show` puts it back after the user closes or minimises it.

It shows only what the desk grants it: without `apps.launch` it has no app tiles and shows each
window by its first letter, without `windows.manage` no open windows, and without
`channels.manage` each window's swatch only shows its channel. Any module with the same
permissions (`apps.launch`, `windows.manage`, `channels.manage`, `auth.signOut` and
`screen.reserve`) can be the desk's dock in its place.

`@qordia/launcher` is a search box near the top of the primary monitor. As the user types, it lists
the desk's apps, the user's saved workspaces and the other modules' commands whose names hold what
they typed. Enter opens or runs the first, the arrow keys move between them, and Escape, or going
to another window, hides it. Its command `qordia.launcher.show`, first in the tray menu and on
Ctrl+Space, shows it.
It asks for `apps.launch` and `workspaces.manage`, and lists apps and workspaces only where the desk
grants them.

`@qordia/inspector` shows a developer [the desk as it is](#inspecting-the-desk): its windows,
modules, channels with their contexts, listeners and activity, read again each second while its
window shows. Each context's JSON shows once it is opened. A desk started with `--dev` gets the
runtime's own after the modules it lists, with only `desk.inspect`, unless it lists the package or a
module whose id clashes with `qordia.inspector`, so a desk with no other tray command has it as its
home. Any other desk that lists it shows only why it cannot read the desk. Its command
`qordia.inspector.show` is in the tray menu. It needs `desk.inspect`.

## Changing a module while the desk runs

On a desk started with `--dev`, the runtime checks the `main` and the `qordia-module.json` of each
module whose files are on this computer every half second: one in a folder the desk lists, a
package in `node_modules`, or one of Qordia's own. Once `main` has changed, and stayed the same for
one check so that a build has finished writing it, the module's window hides and loads its page
again, as a new page starts: `activate` runs again, and what the old page listened to or handled
has gone. A file that is missing or empty, as while a build writes it, counts as no change, and
while the desk is locked or nobody is signed in, changes wait. Only `main` is checked, so a module
split into more files reloads when its `main` is written. A changed manifest applies only once the
desk starts again: until then the desk keeps its permissions, window and contributions, which the
log and the inspector's activity say.

## Testing

[`@qordia/testing`](fdc3.md#testing-apps-without-the-runtime) runs modules on the real runtime,
compiled to WebAssembly:

```ts
import { createDesk } from '@qordia/testing';

import manifest from '../qordia-module.json';
import auditLog from './index';

const desk = await createDesk(deskManifest, { modules: [{ manifest, definition: auditLog }] });
const { fdc3 } = await desk.connect('blotter');
```

Each module is on the desk as if its package were installed, with no ceiling. Its window opens as
the desk starts, and `createDesk` resolves once every module has activated, or rejects with the
error of one that failed. `{ dev: true }` starts the desk as `--dev` does. The desk starts with one
monitor of 1920 by 1080 at 96 dpi, with no taskbar. `desk.setMonitors(monitors)` changes them, the
primary one first, in physical pixels as the system has them, and lets the change settle, so
modules hear it as they do in the runtime, though a strip a module keeps leaves the test desk's
work area as it is.
