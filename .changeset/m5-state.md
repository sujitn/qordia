---
'@qordia/platform': minor
'@qordia/protocol': minor
'@qordia/testing': minor
---

Apps keep state on the desk with `state.get`, `set`, `delete` and `subscribe`. With the `state.shared`
permission they share it. The desk opens with the windows it had, and `workspaces` saves and restores
them by name. `app.onSaveState` and `getSavedState` keep state for each window. The manifest's `state`
section changed: `state.remote` replaces `state.url`.
