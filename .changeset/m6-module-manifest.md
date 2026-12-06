---
'@qordia/protocol': minor
---

`@qordia/protocol` has the types of the module manifest (`qordia-module.json`), `ModuleManifest`
and its parts. The platform manifest's `modules` entries take `permissions` (the most the module
may have), `settings` and `hotkeys`, and there are five new permissions: `channels.manage`, and
`intents.resolve`, `notifications.manage`, `broadcasts.intercept` and `desk.inspect`, which only
modules may have.
