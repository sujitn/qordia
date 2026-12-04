---
'@qordia/platform': minor
'@qordia/protocol': minor
'@qordia/testing': minor
---

Users sign in to a desk whose manifest has an `auth` section, and apps get access tokens with
`auth.getToken`. `auth.getUser`, `signOut`, `onSignOut` and `onSessionChange` tell and change who is
signed in. The `auth` section takes a `redirectUri` and a `session` policy, the `auth.signOut`
permission lets an app sign the user out, and errors have the code `unauthenticated`.
