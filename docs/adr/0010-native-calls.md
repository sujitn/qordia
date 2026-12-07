# 0010: Native calls, and the dock's reserved edge

- Status: accepted
- Date: 2026-12-07
- Milestone: M6 follow-up (pulls one dock option forward from E5)
- Changes: ADR 0001, which has no layer below the adapters, and rule 9 of
  docs/ENGINEERING_STANDARDS.md, which forbids `unsafe` in every crate

## Context

A trading desk keeps its dock on an edge of the screen, and wants windows maximised beside it, not
under it: the way they maximise beside the taskbar. Windows does this for an "app bar": a window
that registers an edge with the shell, which then takes that strip out of every program's work
area. The only way in is one system call, `SHAppBarMessage` (shell32).

No safe Rust wrapper of it exists. winsafe, which we use for the other Windows calls, does not
have it in 0.0.29, its latest, and the bindings that do (`windows-sys`, `windows`) are `unsafe`
extern functions. So reserving an edge takes `unsafe` code of our own.

Tauri's window message hook is internal, so the dock's window cannot hear the shell's app bar
notifications (the taskbar moved, a full-screen program opened) without subclassing the window,
which is more `unsafe` code.

macOS has no API we know of that lets one program reserve screen space for others. Linux has
`_NET_WM_STRUT_PARTIAL` on X11, for later.

## Decision

### One layer for native calls

Crates named `qordia-sys-*` are a new layer, `Sys`, below the adapters and beside the core: they
make system calls that no safe crate wraps, and nothing else. Only adapters may depend on them, and
they depend on no crate of ours. They are the only crates where `unsafe` code may appear.

- The workspace keeps `unsafe_code = "forbid"`, so every other crate and every target of it,
  tests and examples included, cannot opt out.
- Cargo cannot inherit the workspace lints with one of them changed, so a `Sys` crate copies them
  with `unsafe_code = "deny"`, and `cargo xtask check hygiene` fails if the copy drifts. Each
  function that makes a call allows `unsafe_code`, and each `unsafe` block has a `// SAFETY:`
  comment, which the workspace lint `clippy::undocumented_unsafe_blocks` requires.
- `cargo xtask check deps` checks the layer. Review keeps a `Sys` crate to system calls.
- Its public API is safe. It takes window handles as numbers, not pointers.

The first is `qordia-sys-windows`, on Microsoft's `windows-sys`, with an `AppBar` that registers a
window, asks the shell where it may go, and gives its edge back when dropped. It gives the shell
`WM_NULL` as the message for its notifications, which every window ignores: we hear none of them
(see above).

### Reserving an edge

- A module may keep an edge of the primary monitor for its own window, with the modules-only
  permission `screen.reserve`: `ctx.window.reserveEdge({ edge, thickness })`, or `null` to give it
  back. It resolves with whether the desk keeps edges at all, which only Windows does; elsewhere
  the module places its window itself.
- The runtime keeps the edge while the window shows. It notes what the module asked for, and asks
  the window host (`WindowHost::reserve`) to keep the edge as the window shows and to give it back
  as the window hides, which locking the desk and reloading the module do too. A window that
  closes, as on sign-out and quit, gives its edge back with it.
- The Tauri adapter proposes the strip from the monitor's full bounds, `thickness` logical pixels
  deep at the monitor's scale, lets the shell move it off the taskbar and other bars, keeps that
  depth from where the shell put it, and puts the window where the shell grants. It does not use
  the work area, which already leaves out a strip the window holds.
- If the runtime dies without giving the edge back, the shell gives it back: in a test, the work
  area was whole again within a second of the process being killed.
- With no notifications, the module claims its edge again whenever it arranges itself. The dock
  does when its position setting or its scale changes and when it is shown.
- `@qordia/dock` has a `reserve` setting, off by default, and asks for `screen.reserve`.

## Consequences

- One crate may hold `unsafe` code. Review treats a change there like a change to this ADR.
- When Explorer restarts it forgets every app bar, and we do not hear it. The dock's edge is free
  again until the dock arranges itself, as when the user shows it from its command.
- The dock's position, size and auto-hide are E5 settings. A floating or auto-hiding dock will not
  reserve its edge.
- A full-screen program opened over a reserved edge still has the dock on top of it, as now.
