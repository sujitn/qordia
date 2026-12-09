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

`--dev` starts the desk for a developer: it gets Qordia's inspector after the modules it lists, a
module granted `desk.inspect` may inspect it (see
[Inspecting the desk](modules.md#inspecting-the-desk)), and a module on this computer reloads when
it changes (see [Changing a module while the desk runs](modules.md#changing-a-module-while-the-desk-runs)).
Only an argument of its own turns it on: no `qordia://` link can, and starting a desk that already
runs does not change it.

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
| `platform.name` | yes | Display name for the tray, the sign-in page and prompts. |
| `platform.icon` | no | PNG icon for the tray and windows: a path relative to the manifest, or an https URL. |
| `platform.startWorkspace` | no | The workspace to open at start-up. Without it, no app opens, and the user opens apps from the dock or the launcher. |
| `apps` | yes | The desk's apps, as FDC3 App Directory v2 records (below). |
| `workspaces` | no | Named sets of apps to open together: `{ "id", "title", "apps": [{ "appId" }] }`. |
| `auth` | no | How users sign in ([below](#sign-in)). Without it, nobody does. |
| `state` | no | How layouts and app state are kept ([below](#layouts-and-state)). |
| `modules` | no | Modules that extend the desk ([below](#modules)). Without it, the desk gets Qordia's own. |

### Apps

An app is an [FDC3 App Directory v2](https://fdc3.finos.org/docs/3.0/app-directory/spec)
record. `appId`, `title`, `type` (`"web"`) and `details.url` are required. Every other AppD
field is accepted with its AppD name, so an existing AppD record works unchanged. That includes
`name` and `customConfig`, which FDC3 3.0 removed. The only exception is a plain-http URL to a
remote host, which Qordia refuses.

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
- `permissions`: what the app may do beyond FDC3 and its own windows, from its own windows and
  its own origin only. It gets nothing else:
  - `apps.launch`: open windows of the desk's apps.
  - `windows.manage`: see, control and hear from the windows of every app.
  - `state.shared`: read and change the state that apps share.
  - `workspaces.manage`: save, restore, list and delete the user's workspaces.
  - `auth.signOut`: sign the user out of the desk.
  - `channels.manage`: put the window of any app on a user channel, or take it off.
- `auth.scopes`: the OAuth scopes the app may get access tokens for. `openid`, `profile` and `email`
  also let it know the user's id, name and email address.

### Modules

Modules add to the desk: its dock, launcher, notification center and intent resolver are modules,
and so is anything a company adds. Without a `modules` list, the desk gets Qordia's own, which come
with the runtime: its launcher, intent resolver, notification center and dock. With one, it gets
exactly the modules listed, so `"modules": []` gives none, except that a desk started with `--dev`
also gets Qordia's inspector. A desk lists at most 16.

The first command a module puts in the tray menu (`"tray": true`) is the desk's home: the menu leads
with it, and a click on the tray icon or starting the desk again runs it. Qordia's own modules make
the launcher the home. While nobody is signed in, both show the sign-in page instead. If the home
does not run, as before the launcher's page has loaded, a system notification says why. A desk whose
modules put no command in the tray has no home, so while someone is signed in those do nothing;
started with `--dev`, the inspector is its home. On Linux the tray icon takes no clicks, so only the
menu and a second start do.

```json
"modules": [
  { "source": "@qordia/launcher", "hotkeys": { "qordia.launcher.show": "Ctrl+Alt+Space" } },
  { "source": "./modules/channel-log", "settings": { "level": "all" } },
  { "source": "https://modules.acme.example/news/", "permissions": ["apps.launch"] },
  {
    "source": "https://registry.npmjs.org/@acme/audit/-/audit-1.2.0.tgz",
    "integrity": "sha512-…"
  }
]
```

- `source` (required): an npm package name, the path of the module's folder relative to this
  manifest (starting with `./`), or the URL of its folder. Each holds a `qordia-module.json`. With
  `integrity`, it is the path or URL of the module's `.tgz` instead. Each module is listed once.
- `integrity`: pins the module to one `.tgz`: its sha512 hash, as npm writes `dist.integrity`.
  `npm view @acme/audit@1.2.0 dist.tarball dist.integrity` prints the URL and the hash. The module
  runs only if the file matches, checked on every start, so a changed file, on the server or in
  the desk's copy, never starts. The runtime keeps a copy among the desk's local data, and loads
  the file again only when the copy does not match. [Machine policy](policy.md#modules) can run
  only pinned modules (`RequireModuleIntegrity`).
- `permissions`: the most the module may have. It gets the permissions its own `qordia-module.json`
  asks for that are also listed here, so `[]` gives it none. A module from a folder at a URL other
  than localhost must have this list, because its manifest could change after the desk listed it;
  a pinned one cannot change.
- `settings`: values for the settings the module declares, by name.
- `hotkeys`: keys for the module's commands, by command id, in place of the module's own. They
  work while a window of the desk has the keyboard; see [hotkeys](modules.md#commands-and-dock-items).

A pinned module's `.tgz` on a registry that wants sign-in, as most companies' do, is fetched with
the registry's token. The token is never written in the manifest: it is kept in the user's
keyring, in the entry `registry:` followed by the registry's origin, such as
`registry:https://npm.acme.example`. A token alone is sent as `Bearer`, as npm sends an
`_authToken`; a whole `Basic …` value, as for a feed that wants a user and password, is sent as it
is. The runtime sends it over https only, only for that origin's `.tgz` files, and never after a
redirect to another origin. When there is no token, or the keyring cannot be read, the `.tgz` is
fetched without one. Once the desk keeps a matching copy, it fetches nothing.

On Windows, IT or the user keeps it with `cmdkey`, which needs no administrator and asks for the
token, so that it stays out of the command history:

```
cmdkey /generic:registry:https://npm.acme.example.Qordia /user:token /pass
```

On macOS, `security add-generic-password -s Qordia -a registry:https://npm.acme.example -w`
asks for it. That line is not yet tested on a Mac, nor whether the Mac asks the user to let the
desk read it; macOS is tested with M9.

Five permissions are for modules only, and a manifest that gives one to an app is rejected:
- `intents.resolve`: answer the user's intent choices. Only the first module granted it does.
- `notifications.manage`: receive the desk's notifications, and have the operating system show them. Only the first module granted it does.
- `broadcasts.intercept`: see each context apps broadcast before it is delivered, and stop it.
- `desk.inspect`: see the desk's windows, channels, contexts, listeners and modules, on a desk
  started with `--dev` only.
- `screen.reserve`: keep a strip along an edge of the primary monitor for the module's window while
  it shows, so other windows maximise beside it. Only Windows keeps one (see
  [its window](modules.md#its-window)).

### Sign-in

With an `auth` section, users sign in through your OpenID Connect provider before any app opens:

```json
"auth": {
  "issuer": "https://login.microsoftonline.com/<tenant id>/v2.0",
  "clientId": "<client id>",
  "scopes": ["profile", "api://trading/trades.read"],
  "session": { "idleMinutes": 15, "maxMinutes": 600 }
}
```

| Field | What it is |
|---|---|
| `issuer`, `clientId` | Your provider, and the desk's registration there. |
| `scopes` | Every scope the apps declare, so the user signs in once for all of them. |
| `redirectUri` | Where the browser comes back to: `http://localhost/callback` by default. |
| `session` | `idleMinutes` locks the desk when nobody uses the computer, and `maxMinutes` that long after sign-in. Machine policy may also end a session that the provider cannot confirm for a while (`OfflineGraceMinutes`, see [machine policy](policy.md)). |
| `roles` | The roles the desk grants the user, from the groups or roles the provider lists for them. See [roles](#roles). |

Register the desk as a public (native or desktop) client with no secret, the authorization code flow
and refresh tokens:

| Provider | Redirect address to register |
|---|---|
| Entra ID | `http://localhost/callback`, as "Mobile and desktop applications" |
| Keycloak | `http://localhost/callback` |
| Okta, Auth0, Ping | One with a port, such as `http://localhost:47800/callback`, and the same in `redirectUri` |
| Any, where loopback is blocked | `qordia://auth`, and the same in `redirectUri`. Windows only for now |

With a `session`, the provider's ID tokens must have the claim `auth_time`. In Entra ID, add it to the
desk's registration, as an optional claim of the ID token.

#### Roles

A desk can grant its users roles, from a claim of the provider's ID token that lists their groups or
roles:

```json
"roles": {
  "claim": "groups",
  "grants": {
    "trader": ["<trading group id>"],
    "risk-manager": ["<risk group id>", "<audit group id>"]
  }
}
```

- `claim`: the claim, exactly as the provider names it. `groups` by default.
- `grants`: each role and the values of the claim that grant it. A user has a role when the claim
  holds any of its values, matched exactly. A role's name is lowercase letters, digits and
  hyphens. A desk grants at most 32 roles, each from at most 64 values.

The desk works out the roles at sign-in and keeps them with the session, so they change only when
the user signs in again. With `maxMinutes`, that is at least that often; without it, a user moved
between groups keeps their old roles until the session ends. When the `roles` section changes,
every user signs in again at the next start. The desk uses roles from milestone E6; until then it
logs each user's roles at sign-in, so IT can check the grants. Apps do not see them.

The desk's roles decide what the desk shows, not what a service allows: a program running as the
user can change the session the desk keeps. A service checks the user's token itself.

The provider must put the claim in the ID token:

| Provider | Setup |
|---|---|
| Entra ID | In the registration's token configuration, add the groups claim for security groups, in the ID token: it lists group object ids. A user in more than 200 groups gets none, and the desk logs a warning. Then use app roles instead, with `"claim": "roles"`, or send only the groups assigned to the application. |
| Okta | On the org authorization server, set the app's groups claim filter, and add `groups` to `auth.scopes`. On a custom authorization server, add a `groups` claim included in the ID token always. Both list group names. |
| Keycloak | Add a mapper to the client that puts the user's groups, or their realm roles, in the ID token as a list. Not yet tested. |

When the ID token has no such claim, the desk also logs a warning, and the user has no roles.

`pnpm --filter @qordia/shell dev:sign-in` runs a desk against a test provider. To try your own,
copy `examples/sign-in-desk.json` to `examples/tenant.local.json`, which git ignores, put your issuer
and client id in it, and run `dev:tenant`. [Sign-in and tokens](security/auth.md) has the details.

### Layouts and state

Every desk keeps its layouts and its apps' state on the user's computer. The `state` section changes
how, and can add a [state service](state-service.md), which brings them to the user's other
computers:

```json
"state": {
  "remote": { "url": "https://state.acme.example", "scopes": ["api://qordia-state/documents"] },
  "defaults": { "workspace": "Morning" }
}
```

| Field | What it is |
|---|---|
| `local.autosaveSeconds` | How often the open windows are saved for the next start: 5 or more, and 30 by default. |
| `local.mode` | Where the desk keeps its own copy of the user's layouts and state. `cache`, the default, keeps it in a file on the user's computer, so the desk starts without the service and keeps edits made offline until it can send them. `memory` writes none of it to disk: the desk forgets it when it quits, and gets it again from the state service. |
| `remote.url` | The state service: https, or http on localhost. |
| `remote.scopes` | The scopes of an access token for the service. They must be in `auth.scopes`, and no app may have them. |
| `remote.live` | Whether changes made elsewhere arrive at once. `true` by default. |
| `defaults.workspace` | The team's saved workspace, for users who have no last session and no default of their own. |

With `local.mode` `memory`, a desk loses what it has not sent to the state service when it quits:
the changes to its windows since the last autosave, edits made while the service could not be
reached, and sensitive state, which never leaves the computer. Without `remote`, it loses
everything. The mode is about the desk's own copy of the user's documents. What apps store in
their pages, such as cookies and local storage, WebView2 keeps in the desk's folder of the user's
local app data, as in `cache`. Signing in keeps a refresh token in the system's credential store,
such as Windows Credential Manager.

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

The runtime serves only files every part of whose path is a name any system can use: not a
Windows device such as `con.js` or `com1`, nothing ending in a dot or a space, and none of
`\ / : * ? " < > |` or control characters. A request for any other gets 404, on every system.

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
