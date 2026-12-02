---
'@qordia/protocol': minor
---

Ship the generated `PlatformManifest` types from `schemas/platform-manifest.v1.json`: the
desk's branding, apps (FDC3 App Directory v2 records plus `window`, `permissions` and `auth`),
workspaces, modules, sign-in and state service.

`PlatformError.message` is now a plain string. The schema documents its limit (1024 characters),
and the runtime cuts longer messages before they cross a boundary.
