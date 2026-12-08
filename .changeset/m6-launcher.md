---
'@qordia/launcher': minor
'@qordia/ui-kit': minor
---

The launcher is a module, `@qordia/launcher`, which the runtime ships and a desk without a
`modules` list gets, first. It is a search box that lists the desk's apps, the user's saved
workspaces and the other modules' commands as the user types, and opens or runs the one they pick.
Its command `qordia.launcher.show` shows it.

- The runtime: the tray menu lists the modules' commands that have `"tray": true`, in the desk's
  order, above Sign out and Quit, in place of Show launcher. Picked while nobody is signed in, one
  shows the sign-in page.
- `@qordia/ui-kit`: `failures(who)` answers how to log what a module could not do, such as
  `failures('the dock')('hide')` for a promise's `catch`.
