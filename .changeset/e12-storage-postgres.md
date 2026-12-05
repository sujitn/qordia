---
'@qordia/storage-postgres': minor
---

New package. With `QORDIA_STORAGE_PROVIDER=@qordia/storage-postgres`, `@qordia/storage-server` keeps
documents in the Postgres database at `QORDIA_POSTGRES_URL`, in the tables of the Rust state
service, so the two services can share a database.
