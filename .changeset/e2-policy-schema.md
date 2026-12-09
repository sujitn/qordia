---
'@qordia/protocol': minor
---

`@qordia/protocol` has the type of Qordia's machine policy, `Policy`, from `schemas/policy.v1.json`:
the settings IT sets through Group Policy, an MDM profile or `/etc/qordia/policy.json`.

The runtime now applies machine policy as it starts (see `docs/policy.md`). What changes for every
desk, managed or not:
- A desk on this computer resolves on its real path: the relative paths of a linked manifest
  resolve beside the file the link leads to.
- A relative path in a manifest with an encoded slash (`%2F`, `%5C`) or a backslash is not inside
  the desk's folder, so it is refused, for desks on the network too. The folder's own URL may have
  one, as GitLab's do.
- `--dev` gives the inspector and reloads modules only where policy leaves `DevToolsEnabled` on.
- The tray's tooltip ends with "(unmanaged)" on a computer that no policy manages.
