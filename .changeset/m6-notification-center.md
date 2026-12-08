---
'@qordia/notification-center': minor
'@qordia/protocol': minor
'@qordia/ui-kit': minor
---

The notification center is a module, `@qordia/notification-center`, which the runtime ships and a
desk without a `modules` list gets. It shows up to three notifications in the corner of the
primary monitor for eight seconds each, and a button raises its intent with the notification's
context and metadata.

- `@qordia/protocol`: a module's `window` takes `focusable`. Turned off, a click on the window
  leaves the keyboard with the app the user works in, as for toasts.
- `@qordia/ui-kit`: `toast()`, a notification's card, and `button()`.
- The runtime: on Windows, a module's window takes the keyboard only with
  `show({ focus: true })`, as `@qordia/module` says. Before, showing it always did. Elsewhere it
  still does.
