---
'@qordia/protocol': minor
---

A module entry in the platform manifest can pin the module to one `.tgz` with `integrity`, its
sha512 hash as npm writes `dist.integrity`. `source` is then the path or URL of the `.tgz`. The
module runs only if the file matches.

The runtime now serves a bundle's file only if every part of its path is a name any system can
use: not a Windows device such as `con.js`, nothing ending in a dot or a space, and no wildcard,
quote, angle bracket, pipe or control character. A request for any other gets 404, on every
system.
