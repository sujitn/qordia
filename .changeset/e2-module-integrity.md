---
'@qordia/protocol': minor
---

A module entry in the platform manifest can pin the module to one `.tgz` with `integrity`, its
sha512 hash as npm writes `dist.integrity`. `source` is then the path or URL of the `.tgz`. The
module runs only if the file matches.
