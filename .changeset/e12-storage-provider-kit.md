---
'@qordia/storage-provider-kit': minor
---

New package. `StorageProvider` is what a provider implements so that `@qordia/storage-server` keeps
documents in its database. `namespace` and `userKey` name documents as the Rust stores do, and
`longestNamespace` says how long a name can be. `MemoryProvider` keeps documents in memory, and
`checkProvider` checks that a provider keeps them as the server needs, against the real database.
