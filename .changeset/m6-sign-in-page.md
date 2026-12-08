---
'@qordia/protocol': minor
---

The runtime's own page only signs the user in or out, and the launcher module lists and opens the
apps. The runtime refuses that page every other call.

- The first command in the tray menu is the desk's home: a click on the tray icon, or starting the
  desk again, runs it, or brings the sign-in page to the front while nobody is signed in. The
  right button opens the menu. A home or tray command that does not run says why in a system
  notification.
- Without `platform.startWorkspace`, no app opens, and nothing shows in place of one.
