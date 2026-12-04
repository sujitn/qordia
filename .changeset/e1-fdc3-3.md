---
'@qordia/sdk-fdc3': minor
'@qordia/react': minor
'@qordia/testing': minor
'@qordia/platform': minor
'@qordia/protocol': minor
'@qordia/module': minor
'@qordia/cli': minor
---

`window.fdc3` is FDC3 3.0. "Coming from FDC3 2.x" in docs/fdc3.md lists what that removes, changes and
adds.

In `@qordia/react`, `useFdc3Context` now returns `{ context, metadata }`, and `useClearContext` is new.

An app in the desk manifest may have an `fdc3Version`.

Every package needs Node.js 22 or later.
