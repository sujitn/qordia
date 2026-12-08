---
'@qordia/platform': minor
'@qordia/module': minor
'@qordia/protocol': minor
---

A channel picker puts app windows on user channels, and windows say which channel they are on.

- `@qordia/platform`: `channels.join(instanceId, channelId)` with the `channels.manage` permission,
  and `windows.apps()`, the desk's apps as FDC3 `AppMetadata`, with `apps.launch`. `WindowInfo.channel` is the user channel of the
  window's app, or `null`, and the `window.channelChanged` event tells when it changes.
- `@qordia/module`: `ctx.channels`, the same `join`.
- `@qordia/protocol`: `WindowInfo.channel` and `window.channelChanged`.
