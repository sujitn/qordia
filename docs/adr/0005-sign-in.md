# 0005: Sign-in and the crates behind it

- Status: accepted
- Date: 2026-12-03
- Milestone: M4

## Context

M4 signs the desk's user in through any OpenID Connect provider and gives apps access tokens.
[docs/security/auth.md](../security/auth.md) says how, and what it protects against. Three choices
outlive M4: who does the protocol, how the runtime hears back, and what apps can see.

CLAUDE.md named the `openidconnect` crate. Its current release, 4.1, fails `cargo deny`: it needs
`rsa` 0.9 (RUSTSEC-2023-0071) and `chrono` (RUSTSEC-2026-0543, unmaintained).

## Decision

### The protocol's rules are ours, the cryptography is not

`qordia-auth` holds what RFC 6749, 7636 and 8252 and OpenID Connect ask of a public client with one
provider: the sign-in page's address, the redirect, the discovery document and the ID token's
claims. It is pure, so every rule has a test without a provider. Hashes and signatures come from
maintained crates. Signatures are checked in `qordia-adapter-http`, as `jsonwebtoken` needs a
browser's randomness to build for the WebAssembly test desk, which includes `qordia-auth`.

| For | Crate | Why this one |
|---|---|---|
| ID token signatures | `jsonwebtoken` 12, with RustCrypto | Maintained, pure Rust, and passes `cargo deny` |
| PKCE | `sha2`, `base64` | RustCrypto's hash, and the standard encoder |
| Provider requests | `reqwest` | Already loads manifests |
| Loopback redirect | `axum` | M5's state server uses it. `tiny_http` was last released in 2022 |
| Opening the browser | `webbrowser` | Maintained, and needs no Tauri |
| Keyring | `keyring-core` with `windows-native-keyring-store` and `apple-native-keyring-store` | `keyring`'s own docs send applications that choose their store to these |
| Secrets in memory | `secrecy` | Prints nothing, and wipes memory on drop |
| Idle time | `winsafe`, `objc2-core-graphics` | Safe calls to Windows and macOS, so no `unsafe` of ours |
| Mock provider, development only | `oidc-provider` | A full provider, with PKCE, rotation and revocation |

### The provider and the browser report back

`IdpClient` and `Browser` return at once, as `WindowHost` does. What comes of it reaches the runtime
later as a `Report`, through a bounded queue the shell drains. A `qordia://auth` link is the same
report by another way.

### One session for the desk

The session belongs to the desk, not to an app. Apps see four states: `active`, `locked`, `expired`
and `signedOut`. A desk without `auth` is always `active`.

## Consequences

- A provider's quirks are ours to handle. The mock covers the protocol; each real provider needs a
  try with a real tenant.
- Windows keeps at most 2,560 bytes in one keyring entry, and a refresh token must fit.
- `keyring` features on Linux wait for the Linux runtime.
