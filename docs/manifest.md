# The desk manifest (`qordia.json`)

A desk is one manifest: its branding, the apps it can launch, and how they open. The runtime
reads it at start-up, so the same runtime binary runs any desk and nothing is compiled in.
The schema is [`schemas/platform-manifest.v1.json`](../schemas/platform-manifest.v1.json). Add
`"$schema"` with its URL to get completion and checks in your editor.

## Where the runtime finds it

The runtime looks in this order:
1. `--manifest <path or URL>`, such as `--manifest examples/qordia.json` or
   `--manifest https://desks.acme.example/trading/qordia.json`;
2. a `qordia://launch?manifest=<URL>` link. Any web page can open such a link, so the
   runtime first asks the user, showing where the manifest comes from;
3. `qordia.json` next to the runtime binary.

A URL must be https, or http on `localhost`, `127.0.0.1` or `[::1]` for local development.

## A small desk

```json
{
  "$schema": "https://qordia.dev/schemas/platform-manifest.v1.json",
  "platform": { "id": "acme-trading", "name": "Acme Trading", "icon": "branding/icon.png", "startWorkspace": "trading" },
  "apps": [
    { "appId": "blotter", "title": "Blotter", "type": "web",
      "details": { "url": "blotter/index.html" },
      "window": { "width": 900, "height": 600 } },
    { "appId": "chart", "title": "Chart", "type": "web",
      "details": { "url": "https://charts.acme.example/app" },
      "permissions": ["apps.launch"] }
  ],
  "workspaces": [{ "id": "trading", "title": "Trading", "apps": [{ "appId": "blotter" }, { "appId": "chart" }] }]
}
```

## Fields

| Field | Required | What it is |
|---|---|---|
| `platform.id` | yes | The desk's id: lowercase letters, digits and hyphens, starting and ending with a letter or digit. Each desk keeps its own data and storage under it. For a manifest loaded from a URL, the desk is named after this id and the manifest's origin, and the two together are at most 100 characters. |
| `platform.name` | yes | Display name for the tray, the launcher and prompts. |
| `platform.icon` | no | PNG icon for the tray and windows: a path relative to the manifest, or an https URL. |
| `platform.startWorkspace` | no | The workspace to open at start-up. Without it, the launcher opens. |
| `apps` | yes | The desk's apps, as FDC3 App Directory v2 records (below). |
| `workspaces` | no | Named sets of apps to open together: `{ "id", "title", "apps": [{ "appId" }] }`. |
| `modules`, `auth`, `state` | no | Platform modules, OpenID Connect sign-in and the central state service. Accepted and checked now; they take effect in later releases. |

### Apps

An app is an [FDC3 App Directory v2](https://fdc3.finos.org/docs/2.2/app-directory/spec)
record. `appId`, `title`, `type` (`"web"`) and `details.url` are required. Every other AppD
field is accepted with its AppD name, so an existing AppD record works unchanged. The only
exception is a plain-http URL to a remote host, which Qordia refuses.

Other FDC3 apps see `title`, `version`, `tooltip`, `description`, `icons` and `screenshots`
as the app's FDC3 metadata. Other apps load the images, so each `src` must be an https URL
(or http on localhost), or a path relative to a manifest that came from such a URL. An app
lists at most 16 icons and 16 screenshots.

`interop.intents.listensFor` names the intents the app handles, as in AppD:

```json
"interop": { "intents": { "listensFor": {
  "ViewChart": { "contexts": ["fdc3.instrument"], "displayName": "View Chart" },
  "GetPrice": { "contexts": ["fdc3.instrument"], "resultType": "fdc3.valuation" }
} } }
```

Each intent lists the context types it accepts, at most 32. `resultType` and `displayName`
are optional; apps that look for handlers see the `displayName`. An app handles at most 64
intents. Apps raise intents and send context types by exact name, so names must not be blank
or have spaces at either end.

Qordia adds three fields:
- `window`: `width` and `height` in logical pixels (200 to 16384 wide, 150 to 16384 high;
  1024 by 768 by default), and `resizable` (default `true`).
- `permissions`: the platform features the app may use. It gets nothing else. Today:
  `apps.launch`, which allows the IPC commands `plugin:qordia|list_apps` (the desk's apps,
  as `{ appId, title }`) and `plugin:qordia|launch_app` (`{ appId }`, which returns the new
  instance id). An app calls them only from its own windows and its own origin.
- `auth.scopes`: the OAuth scopes the app may ask the sign-in broker for.

### Where an app loads from

`details.url` is one of:
- an https URL, or http on localhost for a dev server;
- a path relative to the manifest, such as `blotter/index.html`. When the manifest is a local
  file, this names the entry page of a **static bundle folder**, which the runtime serves
  itself, so no web server is needed. The folder of the entry page is the bundle's root. It
  must be inside the manifest's folder.

Each bundle app gets its own origin (`http://app-<key>.localhost` on Windows,
`app-<key>://localhost` on macOS), so bundle apps never share cookies or storage. `<key>` is
the `appId` in lowercase, with every character other than a letter or digit replaced by `-`.
Two apps whose ids give the same key, such as `Blotter` and `blotter`, are refused.

When the manifest itself comes from a URL, relative paths resolve against that URL, as on the
web.

## Errors

A bad manifest stops the runtime with every problem it found, each with its JSON path and a
fix:

```
invalid manifest file:///C:/desk/qordia.json
the manifest has 2 problems
at apps[1].details.url: `http://intranet/app` is not https or http on localhost
  fix: use https, or http://localhost for a local dev server
at platform.startWorkspace: `trade` is not the id of any workspace in `workspaces`
  fix: use the id of a workspace in this manifest, or remove `startWorkspace`
```

A JSON syntax error or a field that does not match the schema stops the check at that point,
so fix it and run again to see any later problems.
