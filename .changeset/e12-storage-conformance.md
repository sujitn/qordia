---
'@qordia/storage-conformance': minor
---

New package. `npx @qordia/storage-conformance --url <url>` checks that a storage service in any
language speaks the Storage Protocol v1, as two users: documents, conditions, isolation, limits and
streams of changes. `checkService` runs the same checks in code, and `testIssuer` signs tokens for
them in tests.
