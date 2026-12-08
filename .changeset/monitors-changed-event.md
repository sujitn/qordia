---
'@qordia/protocol': minor
'@qordia/module': minor
'@qordia/testing': minor
---

A module's `window.onMonitorsChange(changed)` calls `changed` each time the monitors change and
settle, within about a second, on every system: a monitor comes or goes, the resolution, the
taskbar, another app bar or a strip a module keeps changes, or a bar moves to another edge.
`DeskEvent` has the event, `monitors.changed`, which every module's pages hear. A test desk's
`setMonitors(monitors)` changes its monitors and lets the change settle.
