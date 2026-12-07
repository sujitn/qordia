---
'@qordia/protocol': minor
---

Modules' command hotkeys work: one runs its command while someone is signed in and a window of the
desk has the keyboard. The desk takes the key from the system only then, so other programs keep it.
The launcher's `qordia.launcher.show` is on Ctrl+Space, and a desk gives it another key with
`modules[].hotkeys`.
