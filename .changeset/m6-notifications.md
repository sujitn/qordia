---
'@qordia/platform': minor
'@qordia/module': minor
'@qordia/protocol': minor
'@qordia/testing': minor
---

Apps and modules show the user notifications with `notifications.create`, whose buttons raise FDC3
intents with the notification's metadata. The module granted `notifications.manage` first shows
them, with `ctx.notifications.onCreated`; without one, the operating system does. A test desk lists
the operating system's in `desk.systemNotifications`.
