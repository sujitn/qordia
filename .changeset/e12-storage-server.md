---
'@qordia/storage-server': minor
---

New package. `qordia-storage-server` serves the Storage Protocol v1 with documents in the database
of a provider package, chosen with `QORDIA_STORAGE_PROVIDER`. It trusts the tokens of one issuer
and audience, and keeps users apart by the token alone. `createStorageServer` makes one in code. See
`docs/storage-server.md`.
