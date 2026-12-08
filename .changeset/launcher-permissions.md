---
'@qordia/launcher': patch
---

The launcher lists the desk's apps only where the desk grants it `apps.launch`, and the saved
workspaces only where it grants `workspaces.manage`, rather than logging an error each time it shows.
