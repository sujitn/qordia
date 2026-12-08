# 0011: Machine policy, signed desks and pinned modules

- Status: accepted
- Date: 2026-12-08
- Milestone: E2
- Changes: ADR 0001 (two new crates), ADR 0009 (where modules may load from)

## Context

A bank's IT decides what runs on its desktops, through Group Policy and Intune on Windows and an
MDM profile on macOS. Qordia is one signed runtime that opens any desk from a manifest path or
URL, and a link can name the manifest. So IT needs a way to say which desks may open, which
modules they may run, and what they may keep on disk, which no desk's manifest and no user can
widen. "Configure at run time" holds: policy is read as the runtime starts, from where each
system keeps managed settings.

## Decision

### Settings

`schemas/policy.v1.json` names every setting. Codegen makes its Rust and TypeScript types and, in
`policy/`, the templates IT sets them with: an ADMX file and its en-US ADML, a macOS
configuration profile and a sample `/etc/qordia/policy.json`. Codegen also lists each setting's
name and kind, by which the adapter and `qordia-policy` read each setting on its own, rather than
through the generated type, so that a value that cannot be read loses only itself. A setting
arrives in E2 only with something that enforces it; the rest wait for the milestone that does
(see BUILD_PLAN).

Policy is read from:
- Windows: `HKLM\Software\Policies\Qordia` (the machine), then `HKCU\Software\Policies\Qordia`
  (the user). A boolean is a DWORD, 1 or 0. A list is a subkey with values named 1, 2, 3, beside
  a DWORD of the same name that is 1 while the list is set: Group Policy empties the subkey both
  when a list is set empty and when it is disabled, so only the DWORD tells them apart. The
  adapter reads each setting by name and hands on the schema's JSON.
- macOS: the managed preferences of the runtime's bundle identifier, `dev.qordia.desktop`, for the
  machine.
- Linux: `/etc/qordia/policy.json`, for the machine.

### Precedence

The levels, highest first: machine policy, user policy, the desk's manifest, the user's choices
(in E2, `--dev`). Every setting so far restricts, and each decision asks every level on its own
and allows only what all of them allow. So a lower level can only narrow a higher one, and a
user's key cannot sign a desk the machine's list leaves out. This differs from browsers, where
the machine's value replaces the user's: here both apply.

- A setting a level leaves out allows everything it covers. A list that is set, even empty,
  applies.
- A value that cannot be read counts as the strictest the setting can be, and is logged. A
  setting Qordia does not have is logged and ignored.
- Policy that is there but cannot be read stops the runtime: it cannot know what it would have
  refused.
- A computer where no level sets a setting Qordia knows says so in the tray's tooltip,
  "(unmanaged)", and in the log.

### New crates

- `qordia-policy` (domain, pure): reads each level's settings and makes the decisions. Its port,
  `PolicySource`, reads every level; a fake holds them in memory, and a signer makes `.jws` files
  for tests.
- `qordia-adapter-policy` (adapter): `PolicySource` from the registry, the managed preferences and
  the file. It takes where to read as a parameter, so its tests read other places.

### Signed desks

A desk may be signed: `qordia.json.jws` beside the manifest holds a detached JSON Web Signature
(RFC 7515, appendix F) over the manifest's bytes. Only ES256. Its protected header names the key
(`kid`) and a URL, `qordia.url`, which the desk must load from: a folder ending in `/`, or the
manifest's URL. The header lists `qordia.url` in `crit`, so a verifier that does not know it
refuses. Without the URL, anyone could copy a signed manifest beside bundles of their own, and its
relative paths would load them with the desk's sign-in. `qordia manifest keygen` and
`qordia manifest sign` make keys and signatures with Node only. `keygen` names a key by its
thumbprint (RFC 7638), so `sign` needs only the private key; the runtime compares a `kid` as text.

At each level, the desk opens if its place is allowed and that level does not demand a signature
(`AllowedManifestUrls`, `RequireSignedManifest`), or if a key the level trusts
(`ManifestSigningKeys`) signed these bytes for this place. The runtime checks before any fetch
that the desk could open at all, fetches the signature right after the manifest when some level
wants one, and decides on the URL after redirects, before it asks the user about a link. A local
manifest is matched on its real path, with links resolved, and case matters in it except in a
Windows drive letter, as some file systems tell case apart. Some volumes, such as RAM disks, cannot
tell the real path: there the path as given is used, and the desk opens only if every level
allows that place without a signature. A module is checked where it comes from before it is
fetched, and again where it lands after a redirect.

Verification uses the `p256` crate directly, for ES256 alone: `jsonwebtoken` would bring
`getrandom` and every algorithm it has into a domain crate that needs neither. Replaying an older
signed manifest from the same place is not prevented.

### Modules and state

- A module entry may pin a `.tgz` by its integrity hash, as npm writes it. The runtime caches the
  file, checks the hash, and unpacks it with caps on size and count. ADR 0009 has the details.
- `RequireModuleIntegrity` runs only pinned modules and the runtime's own. `AllowedModuleRegistries`
  restricts where pinned and remote modules come from, and `AllowedModules` their ids, with
  prefixes such as `acme.*`. A pinned `.tgz` on this computer is not from a registry, as a folder
  of the desk is not.
- `StateLocalMode` caps what a desk keeps of its state on disk (`memory` keeps none): its layouts
  and documents. The modules a desk pins are kept among its local data whatever the mode, as is
  what the webview keeps. `AllowedStateServices` restricts the state service a desk may use.

## Consequences

- IT can restrict Qordia with the tools it already has, and no setting needs a new runtime.
- A desk outside the allowed places needs a signature and a key IT trusts. Signing is one CLI
  command, but the key is IT's to keep.
- Policy is read once, as the runtime starts. A change applies at the next start.
- The user level exists only on Windows for now. macOS and Linux read the machine's policy.
