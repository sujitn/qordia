---
'@qordia/module': minor
'@qordia/protocol': minor
---

`@qordia/module` writes modules: `defineModule()` runs a module's code in its window, with a
context of its own: the module, its `window.fdc3`, its window, the desk's app windows, events and
workspaces, and signing out. `@qordia/protocol` has the `ModuleInfo` type, and the module
manifest's `main` says that its script passes the module to `defineModule()`.
