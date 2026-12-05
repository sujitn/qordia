---
'@qordia/protocol': minor
---

The manifest has `state.local.mode`. With `memory`, a desk writes none of the user's layouts and
state to disk, and gets them again from the state service when it starts. `cache`, the default,
keeps them in a file as before. `@qordia/protocol` has its type, `LocalMode`.
