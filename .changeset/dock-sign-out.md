---
'@qordia/dock': minor
'@qordia/module': minor
'@qordia/testing': minor
---

The dock signs the user out. On a desk users sign in to, its last tile shows a Sign out button,
which signs them out, so pressing the tile by mistake closes nothing. It asks for `auth.signOut`.

- `@qordia/module`: `ctx.auth.getSession()` answers the session now, or `null` on a desk users do
  not sign in to. It needs no permission. Exports the `ModuleAuth` and `SessionState` types.
- The runtime, and so `@qordia/testing`: modules may call `get_session`, which answers `null` on a
  desk users do not sign in to, to the sign-in page too.
