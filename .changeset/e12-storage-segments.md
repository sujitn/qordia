---
'@qordia/protocol': minor
---

`@qordia/protocol/storage` has `toSegment` and `fromSegment`, the base64url of desks and keys in the
protocol's URLs, which reads only the one spelling of each text, as Rust does. It also lists the
scopes and kinds, in `documentScopes` and `documentKinds`.
