---
'@qordia/cli': minor
---

Add `qordia audit verify [<file or folder>...]`, which checks that no line of the runtime's audit
files was changed, removed, added or moved, and exits with 1 if one was. With no argument it
checks this computer's audit folder. It needs only Node.js.
