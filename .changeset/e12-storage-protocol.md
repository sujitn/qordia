---
'@qordia/protocol': minor
---

The Storage Protocol (`schemas/state-api.yaml`) is frozen as version 1. Desks, keys and `after` are in
base64url in its URLs, and it has a `theme` kind. `@qordia/protocol` now also has the protocol's types:
`DocumentScope`, `DocumentKind`, `DocumentPage`, `DocumentEntry`, `DocumentChanged` and
`Capabilities`, and every other definition of the schemas that no root names. `@qordia/protocol/storage`
has the protocol's limits (`Limit`, from `qordia_core`) and checks generated from its schemas, such as
`isStateDocument`, for storage services and their tests.
