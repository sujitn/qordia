---
'@qordia/intent-resolver': minor
'@qordia/ui-kit': minor
'@qordia/module': minor
'@qordia/protocol': minor
'@qordia/sdk-fdc3': minor
'@qordia/testing': minor
---

The intent resolver is a module, `@qordia/intent-resolver`, which the runtime ships and a desk
without a `modules` list gets. When more than one app or window can handle an intent, it asks the
user, telling an app's open windows apart by number, user channel and whether one is in use.

- `@qordia/module`: `ctx.intents.onChoose(handler)`, with `intents.resolve`, makes a module the
  desk's intent resolver.
- `@qordia/ui-kit`, new: the look and controls of Qordia's own modules, `adoptKit()` and
  `pickList()`, for any module or app.
- `@qordia/protocol`: the `choice.requested` and `choice.cancelled` events.
- `@qordia/sdk-fdc3`: `askUser(ipc)`, the chooser that asks the desk's resolver, now with the
  raise's context.
- `@qordia/testing`: without `chooseIntent`, the resolver module in `modules` asks; a desk without
  one cancels.
