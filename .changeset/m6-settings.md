---
'@qordia/module': minor
'@qordia/protocol': minor
---

Modules read and set the settings they declare.

- `@qordia/module`: `ctx.settings.get(name)` gives the user's value, else the desk's, else the
  default; `ctx.settings.set(name, value)` sets the user's, and `null` takes it back;
  `ctx.settings.onChange(name, handler)` hears each new value, also one set on another computer.
- `@qordia/protocol`: the `SettingChanged` type, and `setting.changed` in `DeskEvent`. A module
  manifest's setting `default` and `enum` are typed as strings, numbers or booleans, not objects.
- The runtime keeps each user's values with their other settings, which sync with the desk's
  state service.
- A setting's name in `qordia-module.json` starts with a letter or digit and has at most 64
  characters; the desk leaves out a module that breaks this, with a fix.
