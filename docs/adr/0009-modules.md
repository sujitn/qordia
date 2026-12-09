# 0009: Modules

- Status: accepted
- Date: 2026-12-05
- Milestone: M6
- Changes: ADR 0002, where only an app's own origin gets its capability, the built-in launcher
  waits for M6, and starting the desk again shows the launcher; and ADR 0003, where the resolver's
  waiting lives in the Tauri adapter

## Context

Everything beyond the kernel is a module on the public module API, our dock, notifications and
launcher included. A company swaps our dock for its own without touching the runtime, and a web
developer writes a module with Node.js only. Modules do more than apps: they answer intent choices,
see every notification, and see what apps broadcast before it is delivered. So they need their own
place in the security model, and limits on how long they can hold the desk up.

## Decision

### A module is its own principal

A module is not an app. It has its own manifest, `qordia-module.json`
(`schemas/module-manifest.v1.json`), at the root of its package or folder: an id, a version, the
runtime versions it works with (`engine`, a semver range over the runtime's version, which a
pre-release runtime matches as its release), its prebuilt ES module script (`main`), the
permissions it asks for, an optional window, and what it contributes.

- Its id is lowercase letters and digits with `.` and `-` inside, at most 56 characters, so that
  its key (the id with `-` for `.`) fits a DNS label after `module-`. No two modules of a desk share
  an id or a key, no module's id followed by `.` starts another's, since contribution ids start
  that way, and no module shares an app's id, or the part of one before its `@`, since FDC3 finds
  an app by either.
- Each instance runs in its own window, labelled `module:<key>:<instance>`, on its own origin: the
  scheme `module-<key>` (`http://module-<key>.localhost` on Windows). Its capability is bound to
  `module:<key>:*`. Windows of modules have a registry of their own, apart from the apps', so
  they are not in `windows.list`, window events, workspaces or the app list.
- A module's window opens hidden when someone signs in, or as a desk without sign-in starts. It
  shows when its module calls `show_window`, hides while the desk is locked, and closes once the
  user has signed out. `window.close()` hides it. A module whose window closes or fails to open
  stays down until the next sign-in, and each session gets new module windows. When the user
  closes it, the host keeps it open and tells the runtime, which hides it: only the runtime closes
  it. It stays on its own page. No window, an app's included, goes to a page on another of the
  runtime's schemes (another app's or module's, or the sign-in page's): Tauri gives such a page the
  window's local capability, and the ACL cannot narrow that to one scheme.
- The runtime loads every module before it starts the desk's windows, since each module's scheme
  must exist by then: from the nearest `node_modules/<name>` above a local `qordia.json` (never
  at a drive's root), from a folder, or from `<url>/qordia-module.json`, all at once. A module
  that cannot be loaded, or whose `engine` leaves out the runtime's version (its package
  version), is left out and logged, and the desk starts without it. So a desk from a link is
  confirmed before anything else of it is fetched, even when it is already running, and starting
  a running desk again hands over after the modules load, up to one fetch timeout later.
- The runtime makes each module's page. It loads `main` as `<script type="module">`, from the
  module's own files or, for a module from a URL, from that URL (which must allow CORS). So the code
  of a module from a URL runs under the module's local capability, unlike a remote app, whose
  capability covers only its own origin (ADR 0002). The desk's ceiling, below, is what limits it.
- A module joins FDC3 with its id as its `appId`. Its intents (`contributes.intents`) make it a
  handler that is never started by `open` or `raiseIntent`: only its running instance is offered.

`qordia-modules` is the domain crate: it parses and checks module manifests (every problem with
its JSON path and a fix, through the same tools as `qordia.json`), builds the desk's `Registry`,
and runs the interceptor `Chain`. It depends on `qordia-manifest` for those tools: issues, the
URL rules, and the intent and hotkey checks. The desk's hotkeys for modules are parsed with the
rest of `qordia.json`, so a bad one is reported at its JSON path.

### Permissions: what the module asks for, within the desk's ceiling

A module gets the permissions its manifest asks for that the desk's entry for it also lists, if
that entry lists any (`modules[].permissions`, its ceiling). `[]` grants nothing. A module from a
URL other than localhost must have a ceiling, because its manifest can change after the desk lists
it; `qordia.json` without one is rejected. A refusal names the file to change: the module's
manifest when it did not ask, `qordia.json` when the ceiling left the permission out. So that this
refusal reaches the module, its Tauri capability lists every command some permission could grant
it, and the runtime, which checks every call, refuses those it lacks. An app's capability lists
only what it is granted, as before (ADR 0002). A module gets no access tokens in M6, no state and
nothing of the user, and none of the commands about an app's own window or its entry in
`qordia.json`. `show_window` and `list_monitors` are for modules only, and a module places its own
window with `move_window` and `resize_window` without an `instanceId`, as it hides it with
`close_window`. `current_module` answers a module's page with
the module, and an app's with `null`, so `defineModule()` runs a module only on its own page.

Five permissions are new. `channels.manage` (put any app's window on a user channel) is for apps
and modules. `intents.resolve`, `notifications.manage`, `broadcasts.intercept` and `desk.inspect`
are for modules only, and a manifest that grants one to an app is rejected. `desk.inspect` works
only on a desk started with `--dev`. Only the first module granted `intents.resolve` answers
intent choices, and only the first granted `notifications.manage` receives notifications.
Another module granted either is told so when it listens. The runtime adds the contributed
notification actions to each notification, so the center needs no call to look them up.

The `Permission` enum is written once, in `platform-manifest.v1.json`. The module manifest refers
to it with `$ref`, and codegen turns such a reference into the other schema's type in Rust (a
typify replacement) and TypeScript (an import), not a copy.

### Where modules come from

A desk entry's `source` is an npm package name, a folder relative to `qordia.json` (starting with
`./`), or the URL of a folder. A package resolves to the nearest `node_modules/<name>` above a local
manifest, as Node does, else to the runtime's built-in copy, which only first-party modules have.
When machine policy does not let the installed copy run (ADR 0011), the built-in copy runs in its
place. `cargo xtask codegen` builds each first-party module into its `dist/`, which is committed,
and the runtime ships each one as a resource beside its executable, in `modules/@qordia/<name>/`.
So building the runtime needs no Node, and a desk needs no `node_modules`.

An entry with `integrity`, a sha512 hash as npm writes `dist.integrity`, pins the module to one
`.tgz`, and its `source` is the path or https URL of that file, whatever its name ends in. The
runtime keeps a copy of the file among the desk's local data, named by the first 16 bytes of the
hash in hex, and uses it while it matches; otherwise it loads the file again, and refuses it unless
it matches. On every start it unpacks the file afresh into a folder of its own process beside the
copy, so a second start, which hands over to the desk that runs, changes nothing that desk uses. It
unpacks only files and folders, every part of whose path is a plain name (the rule the bundle server
uses, in `qordia-permissions`): no links, and no path that leaves the folder, names a drive or a
Windows device, or ends in a dot or a space. It drops the first folder of each path, which npm names
`package`, refuses a file outside any folder, and stops at 32 MiB, of the file and of what it
unpacks to, and at 1000 files and folders. A fetch that may read 32 MiB is allowed the time it takes
at 2 Mbit/s. Once the desk runs, it removes the copies no entry pins any more, and what other
starts unpacked. A `.tgz` without `integrity`, and `integrity` beside a package or a folder, are
errors in the manifest. Machine policy judges a pinned module by where its `.tgz` is, before it is
fetched and after any redirect, not where it is unpacked (ADR 0011).

The hash is checked on every start, before anything of the module runs. While the desk runs, the
module's files are read from its folder, among the user's local data, which the user's own programs
can change, as they can the rest of what the desk keeps there.

Without a `modules` list, a desk gets the intent resolver, notification center, dock and launcher.
With one, it gets exactly what it lists, so `[]` gives none. The one exception is a desk started
with `--dev`, for a developer: it also gets the runtime's own inspector after the modules it lists,
with only `desk.inspect`, so a developer's desk has it with no edit to the manifest. A desk that
lists `@qordia/inspector`, or a module whose id clashes with it, has that one instead, and one that
lists as many modules as it may has none, which is only logged. With `[]`, its command is the only
one in the tray menu, so it is the home. A module that fails to load is skipped and logged, and the
user sees one notification; the desk still starts.

The kernel keeps what must work with no modules: the sign-in page, the tray with Quit, the system
notification when no module receives notifications, and `UserCancelledResolution` when no module
answers intent choices. The runtime shows system notifications with `notify-rust`, not Tauri's
notification plugin, because the plugin replaces `window.Notification` in every page, an app's
too, with one that calls a command apps are not granted.

The runtime's own page only signs the user in or out: the runtime refuses it every other call, and
our launcher module lists and opens the apps. The first command in the tray menu is the desk's
home, which a click on the tray icon or starting the desk again runs (docs/manifest.md says the
whole rule). The runtime makes no other choice for the user: an empty layout opens nothing, so a
desk without a start workspace shows only its modules' windows, such as the dock.

### Contributions are merged in the desk's order

Commands (with hotkeys, and in the tray if asked), dock items, settings, intents, notification
actions and interceptors. Every contribution id starts with the module's id and a `.`. Each list
holds at most 32. When two clash, the earlier module in the desk's list wins and the later one is
reported: a later command loses its hotkey. A dock item whose command no module contributes is
dropped. Dock items and interceptors go by `order`, then the desk's order.

A setting's value is the user's, when the setting allows it, else the desk's
(`modules[].settings`), else its default. The desk may give a command another hotkey
(`modules[].hotkeys`).

Hotkeys work only while a window of the desk has the focus. A global Ctrl+Space would take Excel's
select-column key and the Chinese and Japanese input switch. The system has no hotkey for one
program's windows, so the desk registers its hotkeys globally while someone is signed in and one of
its windows has the keyboard, and unregisters them when that ends. When in doubt it lets them go:
a module window its module hides counts as without the keyboard, and after a lock the desk waits
for a window to get the keyboard again. The runtime decides when; the adapter registers the keys on
a thread of its own, latest wish first, since the system takes them on the event loop. It keeps
them a tenth of a second before it lets them go, as the keyboard moving between two desk windows
turns them off and on, and asks again for a while for a key another desk has not yet let go.

Hotkeys, like the tray, live in `qordia-adapter-tauri` behind a port of the runtime (`Hotkeys`),
not in a `qordia-plugin-*` crate as CLAUDE.md first planned: pages never call them, so they need
no commands or permissions of their own, and the runtime, not a plugin, decides when they apply.

### Interceptors see broadcasts, and may stop them

The only interception point is `fdc3.broadcast`, and a module's interceptors run only with the
`broadcasts.intercept` permission, since they see every context. Each interceptor answers pass or
block; there is no way to change the context, because FDC3 3.0 says a desktop agent forwards
contexts and their metadata unchanged. A blocked broadcast reaches no one, and the app gets the
`AccessDenied` error.

A desk runs at most 8 interceptors at a point: the first 8 in the desk's order of modules, run by
`order`. Each has 1 second to answer, and the whole chain ends 3 seconds after the broadcast
arrived, so the app hears back well before FDC3's 10-second timeout. A broadcast that waits behind
another spends its 3 seconds waiting. An interceptor out of time passes the broadcast, so a broken
module cannot stop the desk: interceptors are for auditing and policy that can fail open, not for
enforcement that must not. After 3 timeouts in a row, an interceptor is no longer asked until its
module reloads. A timeout cut short by the 3 seconds does not count against it. With no
interceptors, broadcasts are not held at all.

The agent holds a broadcast while the interceptors look at it. Its metadata is made when it is
held, so the apps that get it see what the interceptors saw. Should the runtime never release
it, the agent delivers it after 5 seconds. What the same app instance sends meanwhile, and the
user's pick of channel for it, wait behind it, so each instance is answered in the order it
asked. At most 16 messages wait; more are refused, and those calls time out. So no broadcast
skips the interceptors, at the price of timeouts for an app that sends many messages while an
interceptor is slow.

### The resolver's waiting moves to the runtime

The resolver module answers choices through its module API, so the waiting for a choice moves from
the Tauri adapter to the runtime, where it follows ADR 0003's rules: one choice per app window, a
newer one cancels the older, and closing or reloading the window that asked cancels it.

The runtime sends each choice, as a `choice.requested` event, only to the first module granted
`intents.resolve`, once that module calls `listen_choices`, and takes its answer with
`answer_choice`. A choice raised before the resolver listens waits ten seconds for it. A choice
also ends, with a `choice.cancelled` event, when the user closes the resolver's window or the
resolver stops listening. On a desk without a resolver, a choice is cancelled at once.

## Consequences

- Our dock, notification center, launcher and intent resolver use only public packages, so a
  company can replace each one with its own package and no runtime change.
- A module from a folder at a URL runs code its desk did not ship. The ceiling bounds what it can
  do. A desk can pin a module's `.tgz` by its hash instead, and machine policy can require pins and
  restrict where modules come from (ADR 0011).
- Interceptors fail open. A company that must stop some broadcasts whatever happens needs a
  different mechanism.
- Limits: 16 modules per desk, 32 entries in each contribution list, 8 interceptors per point, 16
  messages waiting behind a held broadcast.
