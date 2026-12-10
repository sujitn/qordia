# 0013: Audit records, telemetry and crash reports

- Status: accepted
- Date: 2026-12-10
- Milestone: E4
- Changes: ADR 0001 (new crates `qordia-audit` and `qordia-adapter-audit`), ADR 0010 (the
  WebView2 environment in `qordia-sys-windows`), ADR 0011 (four settings)

## Context

A bank has to show who opened which desk, which modules and apps ran, what policy refused and who
signed in, in its SIEM and for years. Its support desk needs to see how a desk performs across the
fleet, and its developers need to see why an FDC3 message from one app did not reach another.
When the runtime or a webview crashes, someone needs the dump. None of this may carry a token, a
context or a document off the computer, and none of it may go anywhere IT did not choose.

## Decision

### Audit records

`schemas/audit-event.v1.json` is the record. Its schema is closed: each field is a name, an id, a
version, a code from `error.v1.json` or a URL without its user, query and fragment. The one free
text, `reason`, goes through `qordia_core::redact`, the M4 redaction, which now also hides a URL's
user, query values and fragment in any text, logs included, and is cut to 1024 characters. Storage
services give a failure's code and no reason, so the Node service needs no redaction of its own.
The record has no field for a context, a token, a document, a manifest or a policy value, so none
can be put in one.

The domain crate `qordia-audit` owns the record. An `Event` is typed; `Auditor::record` makes its
record, adds the desk and who signed in, seals it and gives the line to every `AuditSink`, the
port. A sink returns at once and never calls back; the auditor's lock is a leaf. Of the records of
one type about one app or module, and for a refused call the same call, ten a minute go out as they
happen, and one record at the end of the minute counts the rest, so a page that keeps calling cannot
flood a SIEM. Names a caller chooses cannot get round it: refused bridge clients count as one
subject, and past 256 subjects in a minute, the rest of each type count as one.

### The hash chain

A desk writes each record as one line that starts `{"hash":"<sha256>",`. The rest of the line, its
body, starts `"prev":"<sha256>","seq":<n>,`. `hash` is the SHA-256 of the body's bytes and `prev`
the hash of the line before in the same run, or 64 zeros for a run's first. Each run of the runtime
is a chain of its own, in files of its own, so two runtimes of a user never write one chain. A file
is named `<start>-<pid>-<seq>.ndjson`, by the run and the `seq` of its first record, so lines
removed from the start of a file break the chain too. Every sink gets the same line. `qordia audit
verify`, in `@qordia/cli`, checks the chain, and both are tested on the same fixture, byte for
byte. A line changed, removed, added or moved breaks the chain where it is; deleting a run's last
lines, or its oldest files, does not, so a SIEM that holds a copy is the record IT relies on.
Storage services write records without a chain, on standard output, where their platform collects
them.

The auditor holds a run's records until the runtime is the desk that runs, and only then seals and
sends them: a desk started again hands over to the one that runs inside Tauri's single-instance
plugin, after it has loaded its manifest and modules, and its records would describe a run that
never was. A run that fails to start flushes what it held, so a refusal is always recorded; a desk
from a link that the user declines writes nothing.

### Sinks

The audit file is always written, in `qordia-adapter-audit`, and rotates at 8 MiB. It is in
`audit/`, beside `logs/` and `crashes/`, in the local data folder of the runtime
(`dev.qordia.desktop`), not of a desk, as policy may refuse a desk before it is known, and records
name their desk. Each line is written as it comes, with no buffer, so a runtime that is killed
loses none. The folder keeps 64 MiB in 1,000 files: as a file starts, the oldest runs' files go,
each run's lowest `seq` first, so what is left of a run is whole to its end. A runtime opens its
file without delete sharing, so another desk's runtime cannot remove a file being written; on
macOS and Linux, where an open file can be removed, it holds an advisory lock that a pruning
runtime tries first. A write that fails stops the run's file, since lines after a gap would read as
tampering. The machine policy `AuditSinks` adds syslog over TLS or TCP
(RFC 5424 framed as RFC 5425 says), OpenTelemetry logs, a Splunk HTTP Event Collector, and JSON
lines posted to any URL. The network sinks are in `qordia-adapter-http` and take the `Network` of
ADR 0012, so they follow the computer's proxies and certificates; syslog, which no proxy carries,
takes only its TLS. They send in batches, retry with backoff and honour `Retry-After` in seconds,
and drop what they cannot hold, counting it in the log. Each has a thread of its own and connects,
and reads its token, only when its first record comes, which is once the run has begun.

As the run ends, the auditor tells every sink so with `AuditSink::end`, which returns at once,
before it waits for any, so a slow destination does not hold the others up. A network sink then
ends its queue, sends what it holds without waiting between tries, and closes what it has open
before its wait is over. A syslog connection is ended (TLS `close_notify`, then the TCP end) and
read until the server closes it, and what the server sends, such as TLS 1.3 session tickets, is
read as it comes. Otherwise Windows resets a connection closed with data unread, and the server
loses what it has not read yet. Syslog connects with the dialer of `Network` (ADR 0012).

The log is written by the same rotating writer, into `logs/`: what the runtime logs, through
`Clean`, to stderr and to files of each run, named by how many lines the run wrote before, within
limits of the same sizes. The writer returns a failed write rather than log it, as it writes the log
too, and the subscriber reports it on stderr. The run then writes no more to that file, the log as
the audit file, so that a disk that stays full costs no line a scan of the folder. This was M9's
task, and E4 does it, as release builds on Windows have no console, and diagnostics collect the log.

### Telemetry

The machine policy `TelemetryMode` is off unless set. `heartbeat`, `metrics` and `full` add more;
when the computer and the user both set it, the lower applies. `TelemetryEndpoint` names the
collector. Telemetry names apps but never the user, and holds no context, token or document.

The runtime exports OTLP/HTTP protobuf itself, with the message types of `opentelemetry-proto`,
rather than run the OpenTelemetry SDK. `opentelemetry-proto` depends on the SDK's crates for
conversions the runtime does not use, so they are compiled in, but nothing of theirs runs. The
SDK's processors block a thread of their own and build their own HTTP client, and one provider
has one service, while each app is a service of its own here.

`qordia-audit` holds the spans and the `Telemetry` port they go through. The runtime has a
`Telemetry` only when policy wants traces (`full`), so it builds no span otherwise. The spans
come from what the agent's `Outbox` says: the FDC3 `traceId` it stamped on the context a
message sent (the app's own, or one it made), and the contexts it delivered, whose metadata
carries that `traceId`. The span id of the message is worked out from the context's metadata:
its `traceId`, the instance that sent it and when the agent took it. So the span of each app
that gets the context names it as parent with no state kept, also when the context arrives in a
later turn: held by an interceptor, or waiting for an app the message opened or for a pick in
the resolver. A `traceId` that is a UUID or 32 hex digits is the trace id as it is, so a
developer finds it in the collector; any other is hashed. No other metadata is read. Platform
calls have a span from the call to its answer, and an app's launch one from when the desk asks
for its window to when its page first joins the agent, which the preload does once the page's
DOM has loaded.

The heartbeat and metrics are gauges in OTLP metrics. `qordia-audit` owns what each round holds
(`Rounds`): the heartbeat as the desk starts and every 15 rounds, and with `metrics` or more, the
desk's readings in every round, each metric naming its desk. The exporter in
`qordia-adapter-http` runs a round a minute on a thread of its own, posts each round as one
request, and is the one place that checks the policy's mode. A round is the runtime's own
(`Runtime::gauges()`: each app's windows, and its queues beside their limits, each lock taken
alone) and its processes' (`sysinfo` in `qordia-adapter-audit`, which refreshes only memory and
processor time).
Metrics are not a port: the shell hands the exporter a closure that reads both. Processor time is
the difference of each process's accumulated time from one round to the next, over a monotonic
clock, not `sysinfo`'s percentage, which on Windows depends on the CPU list it was never asked to
read. The first round has none. `sysinfo` lists every process to find the runtime's, and keeps a
handle to each it lists, about 150 on a developer's computer; knowing WebView2's browser process
from WebView2 itself (E9) would let it read only those. Nothing ends the exporter as the desk
exits, so a round not yet sent is lost: metrics are a trend, unlike audit records and spans.
WebView2's processes are grouped as one; telling one webview's renderer from another's needs
WebView2's COM interfaces, which E9 adds to reload a crashed webview.

Spans go out as audit records do, through one queue: a thread of its own, batches of up to 100,
five tries, and the run's end. The queue and the post are generic over what they carry, so the
audit sinks and the exporter share them.

### Crash reports

`minidumper-child` runs the runtime under a monitor process that writes a minidump when it crashes,
into `crashes/`, where it is moved once whole. The monitor is the runtime's binary run again, which
its environment tells what it is: `main` hands over to it before anything else, so it never reads
policy or the keyring, nor starts Tauri. The runtime starts it on a thread, as connecting to it
takes some 50 ms that the desk's start does not wait for. A panic is logged, and leaves no dump: it
unwinds, which ends its thread or the runtime with no exception, or, once it reaches Windows' code,
aborts with a fail-fast that no handler sees. WebView2 sends the dumps of its own processes to
Microsoft unless the environment says otherwise, and wry makes its environment without asking. So
the Tauri adapter makes each window's environment with `qordia-sys-windows`, as wry would, but with
`IsCustomCrashReportingEnabled`, and WebView2 keeps its dumps here. Every window is built by one
function of the adapter, and Clippy refuses `WebviewWindowBuilder::build` anywhere else, so no
window gets wry's environment, whose different settings would stop it opening beside the others. As
a desk starts, it moves WebView2's dumps into `crashes/`, as `IsCustomCrashReportingEnabled` leaves
them to the host: none is gathered twice, and one WebView2 is still writing stays for the next
start. The folder keeps the newest 32, within 256 MiB. The machine policy `CrashReportUrl` uploads
them in the multipart form Crashpad uses, through `Network`, as the desk starts: a crash that ends
the runtime can send nothing then. Only an answer that the dump itself is wrong refuses one for
good; after any other, the dumps wait for the next start, where an audit batch is dropped, as a dump
cannot be made again. Not set, they stay on the computer, where diagnostics list them. A test
crashes the runtime with `RaiseException`, from `qordia-sys-windows` (ADR 0010), in debug builds
only.

### Diagnostics

Diagnostics zip what shows why a desk misbehaves: the versions, the policy as it is kept, the
manifest, the newest log and audit files of each folder, up to 16 MiB each, and a line for each
crash dump, never a dump. The tray's Collect diagnostics and `qordia-shell --diagnostics <file>`
call one function of the shell, with the manifest the desk loaded, which `Manifest` keeps the bytes
of, or the one `--manifest` names. The flag branches before policy admits the runtime, before the
network, the keyring and the hand-over to a desk that runs, as diagnostics are wanted most when a
desk does not start; it reads the manifest as a desk would, from where policy lets one open, and no
link can pass the flag. It answers on stderr and with its exit code, and in a dialog only when it
has no stderr, as a release build started from Explorer has none, so a script that redirects stderr
is not held up. The manifest and policy are redacted as JSON: each URL loses its user, password,
query and fragment, the value of each name that ends in `token` becomes `[redacted]`, whatever it
is, as `qordia_core::names_secret` says, and so does each value of a module's `settings`; then the
text goes through `redact`. Log files go through `redact` again. Audit files go in as they are, as
their hashes would not survive `redact`, and they hold no secret by construction; the newest files
of each run are whole to its end, so `qordia audit verify` checks them where they are unpacked. A
manifest that is not JSON is left out, as its secrets could not be found. The zip is written by the
`zip` crate, with deflate only.

## Consequences

- IT chooses every destination by machine policy, and nothing is sent anywhere by default.
- A record or a span cannot hold a secret by construction, and tests try. A crash dump can: its
  stacks may hold a token, and its paths name the user's folder. Only IT's `CrashReportUrl`
  sends one.
- The runtime carries its own small OTLP exporter, which must follow the OTLP specification as it
  changes.
- The audit file is evidence on the computer only until it reaches a SIEM.
- On Windows arm64, `minidumper` writes no dumps; Windows Error Reporting can, as docs say.
- The settings wry gives an environment it makes, such as `additional_browser_args` and
  `proxy_url`, do nothing on a desk's windows; the adapter sets the environment's options itself.
  An option of wry's to keep crash reports would let it drop that copy.
