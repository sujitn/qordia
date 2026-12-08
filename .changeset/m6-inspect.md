---
'@qordia/protocol': minor
'@qordia/module': minor
'@qordia/testing': minor
---

A desk started with `--dev` can be inspected. `ctx.inspector.snapshot()` answers a module granted
`desk.inspect` with the desk as it is: its app windows, its modules and those left out, its FDC3
channels with their latest contexts, each instance's listeners, and what happened lately, such as
FDC3 messages, connections and events. On any other desk it rejects with `permission_denied`. `createDesk(manifest, { dev: true })` starts a test desk the same way.
