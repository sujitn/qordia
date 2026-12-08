---
'@qordia/module': minor
'@qordia/protocol': patch
---

A module's window without a frame may be as small as 32 by 32, so a bar or a one-line toast fits:
`ctx.window.setBounds()` and the module manifest's `window` take sizes from there. An app's
window is still at least 200 by 150.
