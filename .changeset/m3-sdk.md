---
'@qordia/protocol': minor
'@qordia/platform': minor
'@qordia/react': minor
'@qordia/sdk-fdc3': minor
'@qordia/testing': minor
---

`@qordia/platform` opens, moves, resizes, focuses, closes and lists windows (`windows`), follows
what happens to them (`windows.onEvent` and `events`), and reads the app's manifest entry
(`app.getManifest`). Every failure is a `QordiaError` with a `code` to act on.

`@qordia/react` has `useFdc3Context`, `useIntentListener`, `useUserChannel` and `useWindow`.

`desk.connect(appId)` in `@qordia/testing` now returns the app's platform API with its
`DesktopAgent` as `fdc3`, instead of the `DesktopAgent` alone, as does `onLaunch`. Its `install()`
makes the test's page that app's, for testing components.

`@qordia/protocol` no longer exports `invoke` and `channel`. Pages reach the runtime through the
`connection` the runtime gives them, so apps bundle no Tauri code.
