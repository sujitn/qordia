# Audit records, telemetry, crash reports, the log and diagnostics

What Qordia records about what it did, what it may send about how it runs, what happens when it
crashes, what it logs, and how to collect it all to show a problem. Nothing here leaves the computer
unless machine policy, or the user, says where it goes, and none of it ever holds a token, an FDC3
context or a document. See [ADR 0013](adr/0013-audit-and-telemetry.md) for why it works this way.

## Audit records

An audit record says what the runtime did that IT may have to account for: the policy it started
with, the desk and modules it loaded or refused, who signed in and out, the apps that started and
closed, and the calls it refused. Storage services record the documents they wrote and deleted,
and the requests they refused, by place but never by content.
[`schemas/audit-event.v1.json`](../schemas/audit-event.v1.json) is the record.

| Type | When |
|---|---|
| `policy.applied` | The runtime read machine policy: the levels and the names of the settings set, never their values. A failure when policy stopped the runtime. |
| `manifest.loaded`, `manifest.rejected` | The desk's manifest loaded, with the key that signed it, or was refused. |
| `module.loaded`, `module.rejected` | A module loaded, or was left out. |
| `auth.signIn`, `auth.signOut`, `auth.sessionLocked`, `auth.sessionExpired` | The user's session changed. |
| `permission.denied` | An app or a module made a call it has no permission for. |
| `app.launched`, `app.closed` | An app's instance started or closed. |
| `bridge.connected`, `bridge.rejected` | A process connected to the local bridge, or was refused (from M7). |
| `workspace.published` | A team workspace was published (from E6). |
| `update.applied`, `update.rejected` | The runtime updated, or refused an update (from M9). |
| `storage.written`, `storage.deleted`, `storage.refused` | A storage service wrote or deleted a document, or refused a request. |

Each record names the program and its version, the computer, the Windows account (`DOMAIN\name`,
read from the runtime's own token, so it is the same with or without the network) and, once known,
the desk and the user's id at their identity provider. A failure has a `code`, such as
`permission_denied`, from the closed set of [`error.v1.json`](../schemas/error.v1.json), for SIEM
rules to match. The desk's URL, and where a module comes from, have no user, query or fragment. In
the one free text, `reason`, anything that looks like a secret, including a URL's user, the values
of its query and its fragment, is replaced by `[redacted]`. Of the records of one type about one app
or module, and for a refused call the same call, ten a minute go out as they happen; one record at
the end of the minute counts the rest in `count`. Refused bridge clients, which may claim any name,
count as one, and so do subjects past the first 256 in a minute, so that new names cannot get round
the limit.

### The audit file and its chain

The runtime always writes its records to files of its own in its audit folder:
`%LOCALAPPDATA%\dev.qordia.desktop\audit` on Windows, shared by every desk. Each record is written
as it happens, so a runtime that is ended loses none. A file is named by the run and the first
record in it, such as `20261210T143005123Z-4321-0.ndjson`, and holds at most 8 MiB. The folder keeps
at most 64 MiB in 1,000 files: past them, the oldest files go first, but never one that a running
desk writes. If a file cannot be written, as when the disk is full, the run writes no more to it,
and says so in its log.

A desk that does not run records nothing: a desk started again hands over to the one that runs,
and a desk from a link that the user does not open writes no file. A desk that policy, or its
manifest, stops from starting still records why.

Each run of the runtime is a chain: every line starts with the SHA-256 of the rest of the line, and
holds the hash of the line before. So a line that was changed, removed, added or moved breaks the
chain where it is. Check the files with:

```sh
npx @qordia/cli audit verify
```

It reads the audit folder, or the files and folders given, and exits with 1 if a chain is broken.
Removing the last lines of a run, or its oldest files, does not break a chain, so the copy in a SIEM
is the one to rely on.

### The records of storage services

`@qordia/storage-server` and the Rust state service write a record for each document they write or
delete, and for each write or delete they refuse, as one line of JSON on standard output, where
their platform collects it (`docker logs`, or the cluster's log collector). Nothing else goes there:
they log on standard error. The records have no
chain, so `qordia audit verify` is for the runtime's files only. The user is the token's issuer and
subject, once the token is verified. A request refused before that names no user, desk or place, so
whoever sends one cannot choose what its record says. Otherwise the desk and the place, its scope,
kind and key, are named when the request spells them as the protocol does. A refusal has its `code`
and no `reason`. Reads are not recorded, nor is the document or the token.

A write or a delete that the database takes too long over is refused with the code `timeout`: the
database may still finish it. The state service finishes a write or a delete and records it even if
the desk goes away first. Its records wait in a queue of 1,024 for standard output. While the queue
is full, writes and deletes wait for room and reads go on; once 1,024 writes and deletes are under
way, it answers more with 503 until the queue drains. Records still in the queue when the service is
stopped are lost.

### Sending records to a SIEM

The machine policy `AuditSinks` lists where else the records go, each a URL, eight at most. Each
gets the same lines as the file, so a copy in a SIEM checks with `qordia audit verify` too.

| URL | Where | As |
|---|---|---|
| `syslog+tls://host:6514` | A syslog server, over TLS, as RFC 5424 and RFC 5425 say. | One message per record: facility 13 (log audit), severity warning for a failure and informational for the rest, the service as APP-NAME, the record's type as MSGID, and the line as the message. |
| `syslog+tcp://host:514` | A syslog server, over plain TCP. | The same. |
| `otlp+https://host:4318/` | An OpenTelemetry collector, as logs. | OTLP/HTTP protobuf, posted to `v1/logs` under the URL. Each log's body is the line, and its `event.name` the record's type. |
| `splunk+https://host:8088/` | A Splunk HTTP Event Collector. | Events posted to `services/collector/event` under the URL, with the source type `qordia:audit`, the record's time and machine, and the record as the event. |
| `https://host/path` | Any server that takes the records as JSON, one per line, posted. | `application/x-ndjson`, posted to the URL as it is. |

`TelemetryMode` does not apply to them: `off` stops telemetry, not audit records, even to an
OpenTelemetry collector.

Each destination is sent to in batches of up to 100 records, from a thread of its own, so a slow
one holds nothing up. A batch that fails is sent again up to five times, after 1, 2, 4, 8 and 16
seconds, or after the seconds an answer's `Retry-After` asks for, up to a minute (a date there is
not read). An answer that says the records are wrong or not allowed, such as 400 or 401, is not
tried again. What a destination cannot take is dropped once 1,024 records wait for it, and the log
counts what was dropped. As the runtime ends, it waits up to 2 seconds for every destination, with
no more waits between tries, so a desk refused as it starts still reaches the SIEM.

The HTTPS destinations go through the computer's proxy, as every request of the runtime does (see
[network](network.md)). Syslog goes straight to the server. Over TLS it trusts what the runtime's
HTTPS trusts, the computer's CAs and `CustomCAs`, and presents a certificate from
`ClientCertificateIssuers` if the server asks for one. A runtime connects only once its run has
begun: a desk started again, which hands over to the one that runs, connects to nothing.

`http` in place of `https` is allowed on localhost only. A destination that wants a token gets the
one kept in the user's keyring, in the entry `endpoint:` followed by the destination's origin, never
in policy. On Windows, `cmdkey` keeps it with no administrator, and asks for the token, so that it
stays out of the command history:

```bat
cmdkey /generic:endpoint:https://splunk.acme.example:8088.Qordia /user:token /pass
```

A token alone is sent after the scheme the destination uses (`Splunk <token>` to Splunk, `Bearer
<token>` to others). A value with a space in it is a whole `Authorization` value, such as
`Basic …` or `Api-Token …`, and is sent as it is.

## Telemetry

The machine policy `TelemetryMode` says how much the runtime sends to the collector that
`TelemetryEndpoint` names, as OpenTelemetry over HTTP. Left out, it sends nothing.

| Mode | What is sent |
|---|---|
| `off` | Nothing. |
| `heartbeat` | As the desk starts and every 15 minutes, the versions of Qordia and WebView2, the operating system and the desk. |
| `metrics` | The heartbeat and, every minute, the runtime's memory, processor time, windows and queues. |
| `full` | The metrics, and a trace of each FDC3 call, platform call and app launch. |

Telemetry names apps, never the user, and holds no context, token or document. When both the
computer's policy and the user's set `TelemetryMode`, the lower applies. `TelemetryMode` does not
cover audit records or crash reports. A collector that wants a token gets the one kept for its
origin, as for [audit records](#sending-records-to-a-siem).

### The heartbeat and metrics

From `heartbeat` up, the runtime posts gauges to `/v1/metrics` under `TelemetryEndpoint`, as OTLP
protobuf, from the service `qordia-runtime`. Each names its desk (`qordia.desk`), and none names
the computer, whose name often names its user.

| Metric | Unit | What it reads | Attributes |
|---|---|---|---|
| `qordia.heartbeat` | `1` | 1, as the desk starts and every 15 minutes | `qordia.version`, `qordia.webview.version`, `os.description` |
| `qordia.windows` | `{window}` | The windows of an app, opening or open | `qordia.app` |
| `qordia.queue.depth` | `{item}` | What waits in a queue | `qordia.queue` |
| `qordia.queue.limit` | `{item}` | The most that queue holds | `qordia.queue` |
| `qordia.process.memory` | `By` | The memory a group of processes uses | `qordia.processes` |
| `qordia.process.cpu` | `%` | The processor time it used over the last minute, in percent of one core | `qordia.processes` |
| `qordia.process.count` | `{process}` | The processes in the group | `qordia.processes` |

All but the heartbeat come with `metrics` and `full`, as the desk starts and every minute, all of a
minute in one request; processor time from the second minute on, as it is measured from one reading
to the next. The queues are `windows` (the desk's app windows, beside the most it opens),
`fdc3.deliveries` (contexts and answers that wait for an app to start or to listen), `fdc3.results`
(intent results owed), `notifications` (those that wait for the notification center) and `saves`
(workspaces being saved). The groups of processes are `runtime`, the runtime's own, and `webview`,
the WebView2 processes it started, told apart by their name and parents; the runtime never reads a
process's command line. Memory and processor time for each webview's own page come with E9. Readings
not yet sent as the desk ends are lost.

A collector that takes traces only, as Jaeger does, refuses metrics: the runtime drops them, and
says so in its log the 1st, 2nd, 4th, 8th time, and so on.

### Traces

With `full`, the runtime posts spans to `/v1/traces` under `TelemetryEndpoint`, as OTLP protobuf:

- one of each FDC3 message an app sends, named by its type, such as `broadcastRequest`;
- one of each context an app gets, named `broadcastEvent` or `intentEvent`, which follows from
  the span of the message that sent it, also when the context comes later, as to an app the
  message opened;
- one of each platform call, named by its command, such as `move_window`, from the call to its
  answer, with the error code of a call refused;
- one of each app's launch, named `app.launch`, from when the desk asks for its window to when
  its page has loaded and joined the agent; as a page reloads, it joins again with no span. It
  lasts longer than the window's opening, which the `app.launched` audit record marks, and when
  the window first shows a sign-in page of another origin, it holds the time the user takes to
  sign in.

Each app is a service of its own, named by its app id, so a trace crosses apps. A context and
the spans it leads to are one trace: the trace of its FDC3 `traceId`. A `traceId` that is a UUID,
or 32 hex digits, is the trace id as it is, so `5b8efff7-9803-8103-d269-b633813fc60c` is
`5b8efff798038103d269b633813fc60c` in the collector; any other is the first 16 bytes of its
SHA-256. A message that sends no context is a trace of its own.

A span says which app instance it is of, and the channel, the context type and the intent of
its context, cut to 256 characters, as apps name them. It never holds the context, nor what an
app said of it. Times are in milliseconds. A desk sends spans as they come, in batches of up
to 100, from a queue of 1,024: when the collector cannot keep up, the runtime drops spans, and
says so in its log. As the desk ends, it sends what it holds, with its audit records, for up to
2 seconds in all.

`pnpm test:telemetry` checks it against Jaeger 2.23.0: a broadcast from the blotter to the
chart is one trace across both apps, the chart's launch has its span, and with `TelemetryMode`
`off` nothing reaches the collector.

## Crash reports

When the runtime crashes, a process that watches it writes a minidump into the runtime's
`crashes` folder, beside `audit`. That process is the runtime's binary run again as it starts,
which the desk does not wait for: a crash in its first 50 ms or so leaves no dump. When one of
the webviews crashes, WebView2 keeps the dump in the desk's data folder rather than sending it to
Microsoft, and the desk moves it into `crashes` as it next starts. The folder keeps the newest 32
dumps, and no more than 256 MiB of them. A panic is written to the runtime's log, with where it
happened and what it said, but leaves no dump.

The machine policy `CrashReportUrl` sends the dumps as Crashpad does: each in a multipart form,
as `upload_file_minidump`, beside `prod` (`Qordia`), `ver` (the runtime's version) and `ptype`
(`runtime` or `webview`), never the user's name nor the computer's. A desk sends them as it
starts, through the computer's proxies and certificates. A dump the place takes is marked
`.sent`, and not sent again. So is one it refuses for good, by answering that the dump itself is
wrong (400, 413, 415 or 422), and one larger than 64 MiB: each stays on the computer. After any
other answer, or none, it and the rest wait for the next start, as a wrong token or a place that
is down may be put right by then. Two desks that start at once may both send the same dump.
`TelemetryMode` does not apply: only `CrashReportUrl` sends dumps, and left out, they stay on the
computer. Every user of the computer can read the URL, so a key in it must be one meant to be
public, as a Sentry DSN's is; a secret token goes in the Credential Manager under `endpoint:` and
the URL's origin, as for audit records.

A dump is the one thing the runtime sends that may name the user. It holds the stacks of the
process that crashed, which may hold a token the runtime was using, and the paths of the files
it ran, which name the user's folder. WebView2's dumps also hold memory of the page, which may
hold what it showed. A runtime's dump holds no other memory.

`pnpm test:crashes` crashes a page, then the runtime of a debug build, which crashes itself once
the file `QORDIA_TEST_CRASH` names is there. It checks that both leave a dump, that nothing is
sent without `CrashReportUrl`, and that with it each dump is sent once.

## The log

The runtime logs what it does to stderr, and to files of its own in its logs folder:
`%LOCALAPPDATA%\dev.qordia.desktop\logs` on Windows, beside the audit folder, shared by every
desk. Release builds on Windows show stderr nowhere, so the files are the log. A file is named by
the run and how many lines it wrote before, such as `20261210T143005123Z-4321-0.log`, and holds at
most 8 MiB. The folder keeps at most 64 MiB in 1,000 files, oldest first. A run that logs nothing
writes no file. `QORDIA_LOG` sets what is logged, as `RUST_LOG` does: `info` and up when it is not
set. In every line, anything that looks like a secret is replaced by `[redacted]`, as in an audit
record's `reason`.

## Diagnostics

Diagnostics put what shows why a desk misbehaves in one zip, to send to IT or to whoever supports
the desk. There are two ways to collect them:

- In the tray, **Collect diagnostics** saves `qordia-diagnostics-<time>.zip` in the user's
  Downloads folder, with the manifest the desk loaded, and says where.
- `qordia-shell --diagnostics <file>`, with `--manifest <path or URL>` as when a desk starts, writes
  the zip to `<file>` and opens no desk, so it works when a desk does not start. It reads the
  manifest as a desk would, only from where machine policy lets a desk open. It says on stderr where
  the zip is, or why it could not write it, and exits with 0, or with 1 if it could not. A release
  build on Windows is not a console program, so a console neither waits for it nor shows what it
  says. A script waits for it and reads its answer with
  `Start-Process -Wait -PassThru -RedirectStandardError <file>` in PowerShell. Started with no
  stderr, as from Explorer, or by `Start-Process` or `start` without a redirect, it says the same in
  a dialog, and waits until someone closes it. So a scheduled task or a remote-management tool must
  redirect stderr as above.

| File | What it holds |
|---|---|
| `versions.json` | The runtime's version, WebView2's, the operating system and the processor's architecture |
| `policy.json` | The computer's policy and the user's, as they are kept |
| `manifest.json` | The desk's manifest |
| `logs/` | The newest log files, up to 16 MiB |
| `audit/` | The newest audit files, up to 16 MiB, as they are |
| `crashes.txt` | A line for each crash dump: what crashed, when, its size and whether it was sent. Never a dump |
| `problems.txt` | What could not be collected, and why, if anything was not |

In `policy.json` and `manifest.json`, every URL loses its user, password, query and fragment, the
value of each name that ends in `token` is `[redacted]`, whatever it is, and so is each value of a
module's `settings`. Then, as in the log, anything that looks like a secret is `[redacted]`.
Elsewhere in the manifest, such as an app's `hostManifests` and `customConfig`, only the rules for
URLs, for names that end in `token` and for what looks like a secret apply, so keep other secrets
out of them. A manifest that is not JSON is left out, as its secrets could not be found, and
`problems.txt` says why. `crashes.txt` also lists the dumps of a desk's webviews that WebView2
still keeps, which a desk gathers as it next starts, when diagnostics come from its tray. Log
files go through the same rule as they are zipped. Audit files go in as they are, so that
`qordia audit verify` checks them where they are unpacked: the files of each run are its last ones,
so it may note that a run's first records are not there, but it finds no chain broken.

The zip names the user and the computer, as audit records say who did what where, and log lines
hold paths in the user's folders. It holds no token, FDC3 context or document. Send it only to
those who support the desk.

`pnpm test:diagnostics` plants secrets in a manifest, in policy and in a log file, and an audit
file, runs `qordia-shell --diagnostics`, unpacks the zip with Windows' `tar`, and checks that each
secret is gone, that the audit files are as they were and verify, and that a manifest that is not
JSON is left out.
