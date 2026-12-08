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
(see above). The shell answers every question about where a bar may go, even about one it has
forgotten, so the only sign that it forgot is that it takes a second registration.

### Reserving an edge

- A module may keep a strip along an edge of the primary monitor for its own window, with the
  modules-only permission `screen.reserve`: `ctx.window.reserveEdge({ edge, thickness })`, at most
  400 logical pixels deep, or `null` to give it back. It resolves with whether the desk keeps
  strips at all (`WindowHost::keeps_edges`), which only Windows does; elsewhere the module places
  its window itself.
- The runtime keeps the strip while the window shows. It notes what the page asked for, and asks
  the window host (`WindowHost::reserve`) to keep the strip as the window shows and to give it
  back as the window hides, which locking the desk and reloading the module do too. A page that
  leaves gives its strip back, and the next asks again if it wants one. A window that closes, as on
  sign-out and quit, gives its strip back with it. One lock holds what each page asked for while
  the runtime decides, from whether the window shows now, and asks the host to keep or give back
  a strip, which waits on no thread of ours, so a window that hides as the desk locks cannot be
  left keeping a strip. A window goes to its strip once it shows. A module that lists the monitors
  gets them as they are now, not as the desk last saw them as it ticked, so it places its window
  in the work area a strip, or anything else, has just changed. Windows the change leaves out of
  reach still wait a whole tick before the desk brings them back, as the window system may move
  them itself, as it moves the dock (below).
- The Tauri adapter notes the strip each window is to keep as it is asked, and applies the latest
  on the main thread, which owns the windows, as the shell expects. A request made on the main
  thread, as when a page reloads, runs at once, ahead of those waiting for it, which then change
  nothing. It proposes the strip from the monitor's full bounds, `thickness` logical pixels deep at
  the monitor's scale, lets the shell move it off the taskbar and other bars, keeps that depth from
  where the shell put it, and puts the window where the shell grants. It does not use the work
  area, which already leaves out a strip the window holds. It registers a bar it holds again
  before each claim, which the shell refuses unless it has forgotten the bar.
- Once the shell grants a new strip, the system may move a window lying in it into the work area,
  after the claim has returned: by exactly the strip's depth, along a left and a top strip, in the
  probe, which fits Windows keeping ordinary windows in work-area coordinates. So the adapter puts
  a window back in its strip as it moves or resizes in the two seconds after each claim, at most
  three times, unless it is minimised. In the probe the dock went back once for each claim and
  stayed. A later move is left alone until the strip is kept again (below). A tool window
  (`WS_EX_TOOLWINDOW`) may not be moved at all; that is untested.
- A new strip leaves the title bars of some windows out of the work area, and the desk brings back
  the windows the user cannot reach. The window host reports whether a window is maximised as it
  reports its size, and the runtime leaves a maximised window to the system: it does not bring one
  back while its title bar lies on a monitor, even under a strip, only once it does not, as when
  its monitor has gone.
- Not every display has the system fit maximised windows to the new work area (below), so the
  adapter does it for the system. Two seconds after a strip is last kept or given back, or a
  maximised window of the desk shows, it fits each window of the desk that shows maximised, not
  full screen, and does not fill the work area of its monitor as the system fills it, with its
  frame hanging evenly over each edge (`qordia-windows` has the geometry). It moves the window as
  the system does, so the window stays maximised, is not raised and does not get the keyboard,
  and still restores to where it was. Other programs' windows are left to the system.
- If the runtime dies without giving the edge back, the shell gives it back: in a test, the work
  area was whole again within a second of the process being killed.
- With no notifications, the desk watches the work area instead. Once the monitors settle after a
  change, as the runtime already waits for before it brings windows back, it has each module
  window that shows keep its strip again, as for a claim (above), so a bar the shell has forgotten
  is registered again. Keeping the same strip again changes no work area, so this stops after one
  more round. A module also claims its edge again whenever it arranges itself.
- If the shell refuses a strip, as when Explorer is not running, the adapter logs it, keeps none,
  and puts the window all along its edge of the work area, over other windows, as the module
  expects it there. It keeps the strip once the shell grants one, as the work area changes when
  Explorer is back.
- `@qordia/dock` has a `reserve` setting, off by default, and asks for `screen.reserve`.

## Consequences

- One crate may hold `unsafe` code. Review treats a change there like a change to this ADR.
- A strip follows the display, the taskbar and Explorer restarting once the monitors settle, a
  tick or two after the change rather than at once. In the probe, the shell was told to forget the
  dock's bar, and the desk had it again within a second. Another app bar took the same edge: the
  system moved the dock into the work area beside it, the desk put the dock back at the edge
  within three seconds, and neither moved again. Explorer itself was not restarted.
- A lasting refusal is untested: the probe's stand-in, the dock's window registered by another
  process, made the shell refuse the dock once and take its next request 40 ms later.
- On the display of a disconnected remote session, Windows did not fit a maximised app to the
  work area as a top strip appeared: after the dock moved there from the left, and after an
  unlock, where apps show again maximised to the whole work area before the dock claims its strip.
  The desk now fits its own windows two seconds later; that has not been seen on that display, as
  the probe has not had it since. Another program's window stays there with its top under the dock
  until the user restores and maximises it again.
- On a connected display Windows fitted a maximised app within a tenth of a second, after the move,
  after an unlock and under a bottom strip, and the desk fitted none. A probe moved the app down out
  of place there without activating it, and it stayed maximised; the next claim fitted it, the
  keyboard stayed where it was, and the app restored to where it had been before it was maximised.
  That display refused to move a maximised window into a strip that is held. With no strip kept,
  an app moved out of place showed again after an unlock still out of place, and taller than the
  monitor; the desk fitted it two seconds later. A window full screen is left alone; none is yet,
  so that is untested.
- The dock's position, size and auto-hide are E5 settings. A floating or auto-hiding dock will not
  reserve its edge.
- A full-screen program opened over a reserved edge still has the dock on top of it, as now.
