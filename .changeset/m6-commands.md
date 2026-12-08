---
'@qordia/module': minor
'@qordia/protocol': minor
'@qordia/testing': minor
---

Modules run each other's commands and see the desk's dock items.

- `@qordia/module`: `ctx.commands.handle(id, handler)` handles one of the module's own commands,
  `ctx.commands.execute(id)` runs any module's, and `ctx.commands.list()` lists them all.
  `ctx.dock.items()` lists the dock items, with their icons as `data:` URLs.
- `@qordia/protocol`: the `CommandInfo`, `DockItemInfo` and `CommandRun` types, and `command.run`
  in `DeskEvent`. A module manifest's dock item icon must be an SVG, PNG, WebP or ICO image.
- `@qordia/testing`: modules on the test desk use commands and dock items too; dock items there
  have no icons.
