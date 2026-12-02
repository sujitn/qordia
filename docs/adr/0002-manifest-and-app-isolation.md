# 0002: The manifest crate, desk identity and app isolation

- Status: accepted
- Date: 2026-12-02
- Milestone: M1

## Context

M1 makes the runtime read a `qordia.json` manifest at start-up and open each app in its own
window. Three questions need answers that outlive M1:

1. Where do manifest checks live? The build plan says "parsing goes in `qordia-types`
   (generated) plus a validation function", but `qordia-types` holds no hand-written logic.
2. How is one desk kept apart from another, and one app from another, when the same runtime
   binary runs any manifest, including one from a URL or a `qordia://` link?
3. How does each app get exactly the IPC commands its manifest grants?

## Decision

### A domain crate owns the manifest

`qordia-manifest` (domain layer) turns manifest text into a checked `Manifest`. It runs in two
stages:
- serde, over the types generated into `qordia-types`, with `serde_path_to_error` for the JSON
  path of a structural error;
- semantic checks that report every problem, up to 20, each with a JSON path and a fix.

The caller does the I/O and passes the text with its location. `qordia-types` stays
generated-only.

`AppId`, `InstanceId` and `AppKey` live in `qordia-core`, because several domains share them.
`AppKey` is the app id lowercased, with every other character replaced by `-`. It is safe in
window labels, URL schemes and host names. The mapping is not injective, so the manifest
rejects two apps that share a key, such as `Blotter` and `blotter`.

### Locations

- Relative paths and URLs resolve against the manifest's own location.
- From the network, only https may load, or plain http on a host that is exactly
  `localhost`, `127.0.0.1` or `[::1]`.
- Files may load only from a local manifest's own folder, or below it. A relative
  `details.url` in a local manifest names the entry page of a static bundle, and the
  bundle's root is the entry's folder.
- This loosens one AppD rule: AppD declares `details.url` as `format: uri`, and we accept a
  `uri-reference`.

### Desk identity

The runtime's app identifier is `dev.qordia.desktop.<desk id>`. The identifier keys the desk's
WebView2 data folder and its single-instance lock. The desk id is:
- `platform.id` for a local manifest;
- `platform.id` plus the manifest's origin (scheme, host and port) for a manifest from the
  network. The origin is encoded injectively: lowercase letters, digits and `.` stay, and every
  other byte, `-` included, becomes `-` and two hex digits. So `desks-acme.example` and
  `desks.acme.example` never share an id.

The whole desk id is capped at `Limit::DeskIdLength`, because it names a folder on disk.

So two desks run side by side, and starting the same desk again shows its launcher. A
manifest from another site cannot claim a local desk's id and inherit its cookies and storage.

### One origin per bundle app

Each bundle app is served from its own registered URI scheme, `app-<key>`:
- `http://app-<key>.localhost` on Windows;
- `app-<key>://localhost` on macOS.

So bundle apps never share storage. Tauri treats a registered scheme as a local origin on both
systems. One shared scheme with per-app subdomains would count as remote on Windows and local
on macOS.

Request paths are decoded once. Backslashes, colons, NUL and dot segments are refused. The
adapter then resolves symlinks and junctions and checks that the file is still inside the
bundle's root.

### IPC through Tauri's ACL, one capability per app

Qordia's commands form a Tauri plugin (`plugin:qordia|…`). Tauri checks a plugin command
against the ACL for every origin. A plain app command is checked only for remote origins, or
when the app declares an app manifest.

At start-up the adapter adds one runtime capability per app:
- It is bound to the window-label glob `app:<key>:*`. Keys never contain `:`, so one app's
  glob never matches another app's windows.
- A bundle app's capability applies to local content only. A remote app's capability applies
  to its own `<origin>/*` and never to local content.
- Its permissions come from `qordia-permissions`, which maps manifest permissions (M1:
  `apps.launch`) to commands (M1: `list_apps`, `launch_app`).

### The built-in launcher, until M6

The tray's "Show launcher" opens the shell's own page. That page lists the desk's apps and
launches them through the same `qordia` plugin commands, under its own capability
(`apps.launch`, local content, the `launcher` window only).

The page calls Tauri's injected `invoke` directly, because `@qordia/protocol` gets its IPC
client in M2. In M6 the launcher becomes a module on the public module API, and this page goes.

### Windows are requested, then reported

`WindowHost::open` and `close` only make requests. On Windows, building a webview inside an
event handler deadlocks, so the host acts later and reports `Opened`, `OpenFailed` or `Closed`.
The registry (`Opening`, then `Open`, then removed) is driven only by these reports. Every
(state, event) pair has a defined result.

### Where the manifest comes from

The runtime looks, in this order, at:
1. `--manifest <path|url>`;
2. `qordia://launch?manifest=<url>`;
3. `qordia.json` next to the binary.

A URL fetch has a timeout and enforces the 1 MiB cap while streaming. It bounds redirects and
applies the network rule to the final URL.

Any web page can fire a `qordia://` link. So a deep-linked manifest must be https (or
loopback http), and the runtime asks before opening it. The prompt leads with the manifest's
origin, because the desk's name comes from the manifest itself. A trusted-origin allowlist
arrives with admin config in M9.

### Gates deferred from ADR 0001

- **miri:** `cargo xtask check miri` runs the core and domain tests under a pinned nightly.
- **cargo-fuzz:** a `manifest` target lives in `crates/qordia-manifest/fuzz`, outside the
  workspace. CI smoke-runs it on ubuntu-latest with nightly. A stable proptest ("parse never
  panics") covers the same property in `cargo xtask check` on every OS.

## Consequences

- A new domain crate is in the layer table. `qordia-permissions` depends on
  `qordia-manifest`, and `qordia-manifest` depends on `qordia-windows` (for `Size`).
- App ids that start or end with punctuation, or that are longer than 59 characters, are
  rejected, because they cannot form a key.
- Plain-http apps on non-loopback hosts are rejected. This includes the http URL in the FDC3
  AppD example.
- Each launch of a bundle app needs only its app's scheme, registered once at start-up. The
  number of schemes is bounded by `Limit::Apps`.
