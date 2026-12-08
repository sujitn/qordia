---
'@qordia/protocol': minor
'@qordia/module': minor
'@qordia/testing': minor
'@qordia/dock': minor
---

A module granted the new `screen.reserve` permission can keep a strip along an edge of the primary
monitor for its window while it shows, with `ctx.window.reserveEdge({ edge, thickness })`, so other
windows maximise beside it. Only Windows keeps one. The dock's new `reserve` setting turns this on.
