---
'@qordia/module': minor
'@qordia/protocol': minor
'@qordia/intent-resolver': patch
---

A module places its own window: `ctx.window.monitors()` lists the monitors, at the scale of the
module's window, and `ctx.window.setBounds({ position, size })` moves and resizes it.
`@qordia/protocol` has the `Monitor` and `Rect` types, and `wholePosition` and `wholeSize`, which
round a page's pixels as the runtime takes them. The intent resolver opens in the middle of the
primary monitor.
