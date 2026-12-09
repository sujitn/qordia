---
'@qordia/protocol': minor
---

`Policy` has three more settings (see `docs/policy.md` and `docs/network.md`):
- `CustomCAs`: CAs that the runtime's own requests trust beside the computer's.
- `ClientCertificateIssuers`: the CAs whose client certificates, from the user's store, the
  runtime may present when a server asks. Windows only for now.
- `OfflineGraceMinutes`: how long a desk keeps working when it cannot reach its identity
  provider, counted from when the provider last confirmed the session. Then the session is
  `expired`, and a desk that starts after that signs in again.

The first two grant trust, so only machine policy sets them: a user's value is ignored.

The runtime's own requests now use rustls, with the operating system checking certificates, in
place of Windows' own TLS. A CA in the computer's trusted roots works as before. Windows' TLS
settings, such as its FIPS policy, no longer apply to them.

On Windows, the runtime's own requests follow the user's proxy settings, a PAC file, WPAD or the
fixed proxy, and sign in to a proxy as the Windows user, with Kerberos or NTLM. `HTTPS_PROXY` and
`NO_PROXY` apply first, on every system (see `docs/network.md`).

A pinned module's `.tgz` on a registry that wants sign-in is fetched with the registry's token,
kept in the user's keyring as `registry:` and the registry's origin, never in the manifest (see
`docs/manifest.md`).

The manifest has `auth.roles`: the roles a desk grants its user, from a claim of the provider's ID
token such as `groups`, worked out at sign-in (see `docs/manifest.md`). `@qordia/protocol` has its
type, `Roles`.
