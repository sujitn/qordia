---
'@qordia/protocol': minor
---

`Policy` has three more settings (see `docs/policy.md` and `docs/network.md`):
- `CustomCAs`: CAs that the runtime's own requests trust beside the computer's.
- `ClientCertificateIssuers`: the CAs whose client certificates, from the user's store, the
  runtime may present when a server asks. Windows only for now.
- `OfflineGraceMinutes`: how long a desk keeps working when it cannot reach its identity
  provider, counted from when the provider last confirmed the session. Then the session is
  `expired`, and a desk that starts or wakes after that signs in again.

The first two grant trust, so only machine policy sets them: a user's value is ignored.

The runtime's own requests now use rustls, with the operating system checking certificates, in
place of Windows' own TLS. A CA in the computer's trusted roots works as before. Windows' TLS
settings, such as its FIPS policy, no longer apply to them.
