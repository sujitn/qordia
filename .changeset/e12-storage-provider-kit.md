---
'@qordia/storage-provider-kit': minor
---

New package. `StorageProvider` is what a provider implements so that `@qordia/storage-server` keeps
documents in its database. `namespace` and `userKey` name documents as the Rust stores do, and
`longestNamespace` says how long a name can be. `MemoryProvider` keeps documents in memory, and
`checkProvider` checks that a provider keeps them as the server needs, against the real database.
`scanFrom` and `scanPage` make the pages and cursors of a scan in the order of namespace and key. A
provider package's default export is a `CreateProvider`, which makes the provider from the server's
environment.
