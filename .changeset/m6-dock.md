---
'@qordia/dock': minor
'@qordia/module': minor
'@qordia/ui-kit': minor
---

The dock is a module, `@qordia/dock`, which the runtime ships and a desk without a `modules` list
gets. It is a bar along an edge of the primary monitor (its `position` setting: `left`, `top` or
`bottom`) with a tile for each of the desk's apps, each open app window with a swatch of its user
channel, which puts it on another, and the desk's dock items. Its command `qordia.dock.show` puts
it back after the user closes or minimises it.

- `@qordia/module`: exports the `WindowInfo` type.
- The runtime: a module's window without a frame has no shadow. On Windows, the shadow came with an
  invisible frame, so `setBounds` put its content 7 pixels right of where the module asked, at
  150%.
- `@qordia/ui-kit`: `adoptKit(css)` adds the page's own styles after the kit's, the `q-flat`
  class is a borderless button, `serially()` runs a task once at a time, and `onScaleChange()`
  hears when the page's scale changes.
