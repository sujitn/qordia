# 0004: The platform SDK's connection, its errors and the test desk

- Status: accepted
- Date: 2026-12-03
- Milestone: M3

## Context

M3 gives apps `@qordia/platform`: windows, their events and the app's own manifest entry, beyond
FDC3. That needs four choices that outlive M3:

1. how code in an app's own bundle reaches the runtime;
2. what an app may do to the windows of other apps;
3. what a failed call looks like;
4. how apps test against it without the runtime.

## Decision

### The preload gives each page its connection

Apps do not bundle Tauri's JS API. The preload, which the runtime ships, sets `window.__QORDIA__`,
a `Connection` with `invoke` and `watch`, beside `window.fdc3` (ADR 0003). It is not enumerable,
and only `@qordia/protocol` reads it. So an app built today runs on a runtime with a newer Tauri.
The object grants nothing: what a page may call is decided by its window's capability and by the
runtime.

The connection, not the SDK, owns the one event channel the runtime gives a page. So two copies of
the SDK in a page, such as an app's and a library's, both hear events.

### The runtime checks every call

`qordia-permissions` maps each command to the grant it needs, and Tauri's ACL is generated from the
same table. The runtime then checks what the ACL cannot see: which window a call is about.

| Call | Needs |
|---|---|
| `windows.current`, `app.getManifest` | nothing |
| `windows.open` | `apps.launch` |
| list, control or hear of the app's own windows | nothing |
| the same for other apps' windows | `windows.manage` |

A page's calls run one at a time, in the order it made them, on one thread with a bounded queue.
That supersedes ADR 0003, where `fdc3_post` ran as an async command.

### Every failure is a `QordiaError`

It is the schema's `PlatformError` as an `Error`, with its `code` and `details`. Tauri refuses some
calls itself with text alone. What its ACL does not allow becomes `permission_denied`, which
`acl_tests.rs` pins to Tauri's wording, and arguments it cannot read `invalid_input`.

### The test desk runs the runtime

`@qordia/testing` runs `qordia-runtime` compiled to WASM, with a window host in memory, behind the
same `Connection`. The permission checks, events and errors in an app's tests are the real ones.

## Consequences

- Positions and sizes are in logical pixels. Exact placement across monitors that scale
  differently waits for M5.
- `close`, `move`, `resize` and `focus` resolve once the window system has been asked. Events tell
  when it has happened, and the window system may refuse.
