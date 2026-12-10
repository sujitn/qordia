---
'@qordia/protocol': minor
---

`@qordia/protocol` has the audit record, `AuditRecord`, from `schemas/audit-event.v1.json`: what
the runtime and storage services did that IT may have to account for, with no token, context or
document in it (see `docs/telemetry.md`). A failure has a `code`, from the same set as
`PlatformError`'s.

`Policy` has four more settings (see `docs/policy.md`):
- `TelemetryMode`: `off`, `heartbeat`, `metrics` or `full`. The lowest any level sets wins, and
  left out, it is `off`.
- `TelemetryEndpoint`: the OpenTelemetry collector telemetry goes to.
- `AuditSinks`: where audit records go beside the runtime's audit file: syslog over TLS or TCP,
  OpenTelemetry logs, a Splunk HTTP Event Collector, or JSON lines posted to a URL.
- `CrashReportUrl`: where crash reports are uploaded.

The last three send data off the computer, so only machine policy sets them: a user's value is
ignored.

The runtime's log hides the user, the query's values and the fragment of every URL in it, as audit
records do. WebView2 no longer sends the crash dumps of a desk's webviews to Microsoft: they stay
on the computer. The runtime keeps a minidump when it crashes too, and sends the dumps only where
`CrashReportUrl` says.

The runtime writes its log to files in its logs folder too, as release builds on Windows have no
console. **Collect diagnostics** in the tray, or `qordia-shell --diagnostics <file>`, writes one
zip of the versions, policy, the manifest, the newest logs and audit files, and the list of crash
dumps, without the secrets in them (see `docs/telemetry.md`).
