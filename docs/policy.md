# Machine policy

Machine policy lets IT decide which desks open on its computers, which modules they run, what
they keep on disk, and which certificates they trust and present. Neither a desk's manifest nor a
user can widen it. Set it with the tools you already use: Group Policy or Intune on Windows, and a
configuration profile on macOS. The runtime reads it each time it starts, so a change applies at
the next start. ADR 0011 records the design.

`schemas/policy.v1.json` defines every setting. `policy/` holds the templates made from it: an
ADMX file with its en-US ADML, a macOS configuration profile, and a sample `policy.json`.

## Where policy lives

| System | Machine | User |
|---|---|---|
| Windows | `HKLM\Software\Policies\Qordia` | `HKCU\Software\Policies\Qordia` |
| macOS | managed preferences for `dev.qordia.desktop` | none yet |
| Linux | `/etc/qordia/policy.json` | none yet |

**Windows.** Copy `Qordia.admx` to `C:\Windows\PolicyDefinitions` and `en-US\Qordia.adml` to
`C:\Windows\PolicyDefinitions\en-US`, or to the domain's central store. The settings then appear
under Administrative Templates, Qordia, for the computer and the user. The settings that grant
trust are under the computer only (see below). To write the registry yourself, use the same keys
the templates write:
- a boolean is a DWORD, 1 or 0;
- a number is a DWORD;
- a text setting is a string;
- a list is a subkey of that name, with string values named 1, 2, 3 and so on, beside a DWORD of
  the same name set to 1. Group Policy empties the subkey both when a list is set empty and when
  it is disabled, so only the DWORD tells the two apart. A subkey with values and no DWORD is
  set too, so to unset a list by hand, delete both. A DWORD other than 1 cannot be read, so the
  list allows nothing.

**macOS.** Start from `policy/dev.qordia.desktop.mobileconfig`. Keep the settings you set, with
your values, and give the profile your own identifiers and UUIDs. Deploy it with your MDM.

**Linux.** Write `/etc/qordia/policy.json`, as in `policy/policy.json`. Only root should be able to
change it.

## How the levels combine

The levels, highest first: machine policy, user policy, the desk's manifest, the user's own
choices. Each decision asks every level, and allows only what all of them allow. A lower level can
narrow a higher one, never widen it. So user policy cannot turn developer mode back on once machine
policy turns it off, and a key trusted only in user policy cannot open a desk that machine policy
leaves out.

- A setting a level leaves out allows everything it covers. A list that is set applies even when
  it is empty.
- A value that cannot be read counts as the strictest that setting can be, and is logged. A
  setting Qordia does not know is logged and ignored.
- If policy is there but cannot be read at all, the runtime does not start, as it cannot know what
  it would have refused.
- A computer where no level sets a setting Qordia knows is unmanaged. Its tray tooltip ends with
  "(unmanaged)".

Five settings grant trust or send data off the computer instead of narrowing:
`CustomCAs`, `ClientCertificateIssuers`, `TelemetryEndpoint`, `AuditSinks` and `CrashReportUrl`.
Under the rule above, a user could add a CA of their own or send records somewhere of their own, so
they are read from machine policy only. A user's value is logged and ignored, and the ADMX offers
them under Computer Configuration only. Left out, they grant nothing and send nothing.
`OfflineGraceMinutes` narrows, as the others do: the shortest any level sets wins, and one that
cannot be read, or is out of range, counts as 0. So does `TelemetryMode`: the lowest any level sets
wins, and one that cannot be read counts as `off`.

When policy refuses something, the error names the level and the setting, says what was refused,
and says what would allow it:

```text
machine policy, AllowedManifestUrls: it does not allow the desk at https://desks.example.org/qordia.json, and it is not signed
  fix: ask IT to allow it, or sign it with a key in ManifestSigningKeys (`qordia manifest sign`)
```

## Settings

| Setting | Kind | What it does |
|---|---|---|
| `AllowedManifestUrls` | list of URLs | Where desk manifests may load from. A desk from anywhere else opens only with a signature from a key in `ManifestSigningKeys`. |
| `ManifestSigningKeys` | list of keys | The public keys whose signatures make a desk trusted, each a JSON Web Key on one line, as `qordia manifest keygen` prints it. |
| `RequireSignedManifest` | boolean | Every desk needs a valid signature, wherever it comes from. |
| `AllowedRuntimeVersions` | semver range | The versions of Qordia that may run, such as `>=0.4, <0.6`. Any other refuses to start. A pre-release counts as its release. |
| `DevToolsEnabled` | boolean | When 0, `--dev` gives a desk no inspector and does not reload modules when they change. |
| `AllowedModules` | list of ids | The module ids desks may run, such as `qordia.dock`, or a prefix such as `acme.*`. |
| `AllowedModuleRegistries` | list of URLs | Where modules may download from: a module's `.tgz`, or a module served from a folder URL. It does not cover modules on this computer. |
| `RequireModuleIntegrity` | boolean | Every module is a `.tgz` pinned by its integrity in the desk's manifest, or one of the runtime's own. |
| `StateLocalMode` | `cache` or `memory` | With `memory`, a desk keeps its layouts and state off the disk, whatever its manifest says. They come back only from the state service. What a desk kept on disk before is not removed. |
| `AllowedStateServices` | list of URLs | The state services desks may keep layouts and state in. |
| `CustomCAs` | list of certificates | Machine only. CAs that the runtime's own requests trust beside the computer's, each the base64 of its DER: the body of a PEM file on one line. Pages trust only the computer's store. See [the network](network.md). |
| `ClientCertificateIssuers` | list of names | Machine only. The CAs whose client certificates the runtime may present, each a part of the issuer's name. Left out, it presents none. Windows only for now. See [the network](network.md). |
| `OfflineGraceMinutes` | number, 0 to 43200 | How long a desk keeps working when it cannot reach its identity provider, counted from when the provider last confirmed the session. Once this time is over and the provider has then been out of reach for a minute, the session expires, and the user signs in again once the provider answers. A desk that starts after this time asks the user to sign in too. A running desk that reaches its provider never locks for this. The desk checks 5 minutes before this time is over, and no more often than every 5 minutes: at 0, every restart asks the user to sign in, and under 10 a restart may; under 5, a session may last up to 6 minutes without the provider. Left out, there is no limit. |
| `TelemetryMode` | `off`, `heartbeat`, `metrics` or `full` | What the runtime sends to `TelemetryEndpoint`: nothing; every 15 minutes the versions, the operating system and the desk; that and every minute the runtime's memory, processor time, windows and queues; that and a trace of each FDC3 call and platform call. Telemetry never names the user, and never holds a context, a token or a document. Left out, `off`. It does not cover audit records or crash reports. See [telemetry](telemetry.md). |
| `TelemetryEndpoint` | URL | Machine only. The base URL of the OpenTelemetry collector's OTLP/HTTP receiver, https or http on localhost. Left out, no telemetry is sent. |
| `AuditSinks` | list of URLs | Machine only. Where audit records go beside the audit file the runtime always keeps: `syslog+tls://host:6514`, `syslog+tcp://host:514`, `otlp+https://host:4318/`, `splunk+https://host:8088/`, or an `https://` URL that takes JSON lines, eight at most. A token for one goes in the Credential Manager, not here. See [sending records to a SIEM](telemetry.md#sending-records-to-a-siem). |
| `CrashReportUrl` | URL | Machine only. Where crash reports are uploaded, as Crashpad sends minidumps, such as a Sentry project's minidump endpoint. Left out, they stay on the computer. See [crash reports](telemetry.md#crash-reports). |

A certificate's base64 is usually 1,000 to 2,000 characters. The Group Policy editor's list box may
not take an entry that long. If it does not, set `CustomCAs` with a Group Policy Preferences
registry item, with Intune, or with a script, as `HKLM\Software\Policies\Qordia\CustomCAs\1` and
so on, beside the DWORD `CustomCAs` set to 1.

### URLs in lists

A URL ending in `/` allows its folder and everything inside it. Any other URL allows only itself.
An entry is an https URL, an http URL on `localhost`, `127.0.0.1` or `[::1]`, or a file URL, with no
query or fragment. A URL whose path has an encoded slash (`%2F`, `%5C`) or a backslash is inside no
entry, as a server or a file system may read it as a step up a folder.

A desk on this computer is matched on its real path, after links are followed:
- Write the folder in its real case, as `dir` shows it. Case matters in a path, except in the
  drive letter on Windows, since some file systems tell case apart.
- A mapped drive is not a real path. Write the share's UNC path as a file URL instead:
  `file://fileserver/desks/trading/`, not `file:///S:/trading/`.
- Spaces are written `%20`, as in `file:///C:/Program%20Files/Acme/Desks/`.
- Some volumes, such as RAM disks and some virtual machines' shared folders, cannot give a real
  path. There the path as given is used, and the desk opens only if every level allows that place
  without a signature.

A `qordia://launch?manifest=<url>` link can be opened by any web page. The runtime checks the URL
against policy before it fetches anything, and refuses a desk that could not open there. The
manifest is checked again where it lands after any redirect.

## Signed desks

A signature lets a desk open from a place that `AllowedManifestUrls` does not list. With
`RequireSignedManifest`, it is the only way any desk opens. The signature is `qordia.json.jws`,
beside the manifest. It names the key that made it and the place the desk may load from, so a
copy of the manifest served anywhere else is not trusted.

The `@qordia/cli` package makes keys and signatures with Node.js alone:

```sh
npx @qordia/cli manifest keygen key.pem
npx @qordia/cli manifest sign --key key.pem --for https://desks.acme.example/trading/ qordia.json
```

`keygen` writes the private key to `key.pem`, which must not exist yet, and prints the public key.
Add that line to `ManifestSigningKeys`. Its `kid` is the key's thumbprint (RFC 7638). Keep
`key.pem` out of any repository. On Windows it takes the permissions of its folder, so write it in a
folder only you can read, such as one in your profile.

`sign` writes `qordia.json.jws`, to serve beside the manifest. `--for` is where the desk loads
from: the manifest's folder, ending in `/`, or the manifest's own URL, written as
[URLs in lists](#urls-in-lists) are. Sign the manifest after its last change and serve it byte for
byte, because any change, even to its line endings, breaks the signature. The runtime fetches
`qordia.json.jws` only when some level wants a signature, from the manifest's URL with `.jws` added
to its path and any query kept. An answer of 403, 404 or 410 counts as no signature. So a presigned
URL, which covers one file, cannot serve a signed desk.

To replace a key, add the new public key, sign with the new key, then remove the old one. A
signature does not expire: an older signed manifest from the same place still opens while its key
is trusted.

## Modules

A module that downloads, a pinned `.tgz` or a module served from a folder URL, is checked against
`AllowedModuleRegistries` where it comes from, before it is fetched, and again where it lands after
a redirect. A module on this computer is not from a registry: a package in `node_modules`, a folder
of the desk, or a pinned `.tgz` there. Every module's id is then checked against `AllowedModules`.
When `RequireModuleIntegrity` refuses a package installed beside the desk, the runtime's own copy
of it runs, if it has one.

`RequireModuleIntegrity` runs only the runtime's own modules and those the desk's manifest pins to
a `.tgz` by its `integrity`. The hash is checked every time the desk starts, so a changed file never
runs. [The manifest](manifest.md#modules) says how to pin a module.
