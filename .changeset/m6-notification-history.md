---
'@qordia/notification-center': minor
'@qordia/module': minor
'@qordia/dock': patch
'@qordia/ui-kit': minor
---

The notification center keeps the session's last fifty notifications in a history panel, which
its dock item and its command `qordia.notification-center.history` show. The panel takes the
keyboard, and closes with Escape or once the user goes to another window. Two settings: `durationSeconds`, how long each notification shows
in the corner, and `toasts`, `desk` or `os`, where new ones show.

- `@qordia/module`: `notifications.showOnSystem(notification)` has the operating system show a
  notification the center was given, and resolves with whether it does, as the system shows five
  in ten seconds at most.
- `@qordia/module`: `window.place(where)` moves the module's window, then sets its bounds with the
  monitors read again, as a move to a monitor of another scale changes their pixels. The dock and
  the notification center place their windows with it.
- `@qordia/ui-kit`: `closeButton(onClose)`, the × of a toast or a panel. Its class is now
  `q-close`, not `q-toast-close`.
- The runtime: `show_on_system`, for the module granted `notifications.manage` first. A
  notification it shows is at most 64 KiB, like any other.
