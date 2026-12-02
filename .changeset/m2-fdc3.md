---
'@qordia/protocol': minor
'@qordia/sdk-fdc3': minor
'@qordia/testing': minor
---

The desk manifest reads each app's `interop.intents.listensFor`: the intents it handles, the
context types each accepts, and their optional `resultType` and `displayName`.

`@qordia/sdk-fdc3` builds a standard FDC3 2.2 `DesktopAgent`: `createDesktopAgent(messaging,
resolver)` puts the FINOS reference proxy over `QordiaMessaging`, which carries the FDC3 Desktop
Agent Communication Protocol over any transport.

`@qordia/testing` runs apps against the real Qordia desktop agent, compiled to WebAssembly, with
no shell: `createDesk(manifest)` takes a desk manifest, and `desk.connect(appId)` returns that
app's connected `DesktopAgent`. The agent answers `getInfo`, event listeners, every channel
call (user, app and private channels), the app calls (`open`, `findInstances`,
`getAppMetadata`) and every intent call (`addIntentListener`, `findIntent`,
`findIntentsByContext`, `raiseIntent`, `raiseIntentForContext` and their results). The test
desk's resolver cancels every choice, so a raise that needs one rejects with
`UserCancelledResolution`. `createDesk(manifest, { onLaunch })` hands the test each
app instance the agent starts, already connected, so it can add the listeners the real app
would.
