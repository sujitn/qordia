# 0003: The FDC3 desktop agent, its wire protocol and `window.fdc3`

- Status: accepted
- Date: 2026-12-02
- Milestone: M2
- Changed by: ADR 0006, which moves it to FDC3 3.0

## Context

M2 makes apps talk through a standard FDC3 2.2 `window.fdc3`. That needs four choices that
outlive M2:

1. which messages carry FDC3 calls between an app and the agent;
2. what implements `window.fdc3` in the app;
3. how there stays exactly one agent, when the shell, the test kit (`@qordia/testing`) and the
   bridge (M7) all need one;
4. how intent resolution, app identity and window lifecycle fit together.

## Decision

### The wire protocol is FDC3's own

FDC3 2.2 defines the Desktop Agent Communication Protocol (DACP): JSON messages for every API
call (`raiseIntentRequest` and `raiseIntentResponse`, `broadcastEvent`, `intentEvent` and so on).
Qordia uses it unchanged for Tauri IPC, for the WASM agent behind `@qordia/testing`, and for the
local bridge in M7.

The schemas are copied verbatim from `@finos/fdc3-schema` and `@finos/fdc3-context` 2.2.3 into
`schemas/fdc3/2.2/` (Apache-2.0). `cargo xtask codegen` bundles them into one schema typify can
read (`crates/xtask/src/dacp.rs`) and generates `qordia_types::fdc3`. The bundling:
- moves every file's definitions into one map and points every `$ref` into it;
- merges each message's `allOf` (its base plus its own fields) into one object, inside the
  union of its base: `AppRequest`, `AgentResponse` or `AgentEvent`. The unions are tagged by
  `type`, so a message is read by its tag, and a bad one fails with the field or type at fault;
- gives the fields a union's messages share one type each (`AppRequestMeta`), and each
  message's own inline fields a name of their own (`RaiseIntentResponsePayload`);
- turns contexts into `serde_json::Value`, so the agent passes them on untouched;
- works around typify: it drops `format`, drops nested titles other than union alternatives,
  and reads FINOS's `anyOf`s as `oneOf`, after checking that each option is a closed object,
  for which the two mean the same.

TypeScript takes the same types from `@finos/fdc3-schema`, generated upstream from the same
files. `cargo xtask check codegen` fails when a copy differs from the published file, so the two
sides cannot drift. All `@finos/*` packages are pinned to exactly 2.2.3.

These schemas live outside `schemas/ipc/`. That folder holds only Qordia's own payloads. The
list of IPC commands stays the `Command` enum in `qordia-permissions`, because the Tauri ACL's
build script needs it at compile time.

### `window.fdc3` is the FINOS reference client

`@qordia/sdk-fdc3` builds `DesktopAgentProxy` from `@finos/fdc3-agent-proxy` over a Qordia
`Messaging`, whose transport is `@qordia/protocol`. The client half is FINOS's code; Qordia
writes the transport. The preload sets `window.fdc3` at once, joins the agent at the page's
`DOMContentLoaded`, then fires `fdc3Ready`. The agent answers `fdc3.open` when the opened app
joins. By then the page's blocking, deferred and module scripts have run, and the calls they
made wait right behind the join, so their listeners are in place before the opener can message
the app. Joining any earlier let an opener message the new app before it had added its
listeners (see docs/conformance.md). An app that adds listeners later, from an async script
or code it loads afterwards, can still miss a message sent the moment it opens, as in any
desktop agent.

The preload is one script. `cargo xtask codegen` builds it and commits it under the Tauri
adapter's `src/generated/`, and the adapter embeds it, so building the runtime needs no Node.
`check codegen` fails when it is stale. The adapter wraps it in a function per window, which
defines the window's app instance and returns at once on any origin but the app's own, so a
sign-in page or a site the app links to gets no `window.fdc3`.

### One agent

`qordia-fdc3` is the agent: pure, synchronous Rust. Routing is one function,
`Agent::handle(now, ids, input)`. It takes one input (an instance connecting, a message from
one, an instance closing) and returns an outbox of messages per instance, or a rejection for an
input it cannot take, such as a malformed message, which the caller logs. The caller passes the
time and the `IdGen` port of `qordia-core`; the runtime delivers outboxes through the
`Transport` port.

The runtime holds the agent behind a lock and delivers each outbox while still holding it.
`Transport::send` never blocks or calls back, so each instance receives messages in the order
the agent produced them. Over Tauri, the preload hands `fdc3_connect` an IPC `Channel`, and the
transport queues each message on the channel of its instance's current page. Tauri hands the
message to the page on the event loop, so the event loop must never wait for the agent's lock:
pages' calls reach the runtime on a thread of their own (ADR 0004), and so do reports of what
happened to windows. The runtime looks the window up and attaches its page's channel with the
agent held, as the agent takes the page, and drops the channel once the window has left the
agent. So no message for the page before a reload reaches the new one, and no channel outlives
its window.

The preload sends its own messages one after another, so the agent
receives them in the order the app made the calls. It hands each message from the agent to the
proxy in a task of its own: the proxy finishes acting on a message, such as adding the listener
a response confirms, only once its promises settle, and the next message may need that. The
tasks come from a `MessageChannel`, which hidden windows do not throttle as they do timers, and
which fake timers in an app's tests leave alone.

`qordia-adapter-wasm` compiles the same crate to WASM with `wasm-bindgen` (no unsafe code
needed) for `@qordia/testing`, inside the whole runtime since M3 (ADR 0004). Its boundary passes
JSON strings, so its tests also run natively.

### Channels

- The user channels are the eight FDC3 recommends, `fdc3.channel.1` to `fdc3.channel.8`.
- User, app and private channels share one namespace of ids. An app channel exists from its
  first `getOrCreateChannel` for as long as the desk runs, since FDC3 has no call to remove one.
  App and private channels have caps of their own (`Limit::AppChannels`,
  `Limit::PrivateChannels`), so an app that names many app channels never blocks private ones.
- A channel keeps the latest context of each type broadcast on it, at most
  `Limit::ContextTypesPerChannel` types and `Limit::ChannelContextBytes` in all; the oldest
  types go first. A context must have a non-empty `type` and fit `Limit::ContextPayloadBytes`,
  or the broadcast fails with `MalformedContext`.
- A private channel belongs to its members: the instance that created it, and the one an intent
  result hands it to. Any other instance gets `AccessDenied`, even with the id. A member leaves
  by `disconnect()` or by closing; the others hear of each context listener it drops, then of
  the disconnect. The channel goes with its last member, which frees its place under the cap.
  A member that starts listening for `addContextListener` events hears at once of the context
  listeners the others already have, as FDC3 requires, so it never misses one added first.
- An instance holds at most `Limit::ListenersPerInstance` listeners of every kind, and a channel
  at most `Limit::ListenersPerChannel` context listeners that name it. Listeners that follow the
  user channel count against their instance only.
- Unsubscribing a listener the instance does not hold succeeds and changes nothing, since FDC3
  defines no error for it.

### Finding intents

`findIntent` lists the manifest's apps that declare the intent for the context type and result
type asked for, in manifest order, then the connected instances listening for it now whose app
declares it for them, or does not declare that intent at all (an app may listen at run time)
when no result type is asked for, since nothing says what such a handler returns.
`findIntentsByContext` lists each intent the manifest's apps declare for the context type, in
manifest order, each with its apps as `findIntent` gives them. An app's own intents come in
name order, as the manifest keeps them by name. A wanted result type matches the same type, and
`channel` matches every `channel<T>`. The intent's `displayName` is the first matching app's.
An intent listener needs a name of 1 to `Limit::IdLength` bytes, or gets `InvalidArguments`.
One over `Limit::ListenersPerInstance` gets `IntentDeliveryFailed`, the nearest error FDC3
defines.

### Intents resolve in the app

When more than one handler matches, the agent answers with the `appIntent` options, as DACP
allows. The proxy then calls the `IntentResolver` the preload gives it, which asks the runtime to
show the built-in resolver window, and raises the intent again at the chosen app. So the agent
keeps no resolver state, and the time a user spends choosing never counts against a message
timeout.

The `IntentResolver` calls `fdc3_choose_intent` with the options, and the command waits for the
user. The options come from the app's page, so the resolver shows each choice once, and only:
new instances of apps whose manifest entry declares the intent, and instances the window
registry has for the app, which may have added a listener at run time. It names them by their
manifest titles and the manifest's display names for the intent, and reads at most every app
and every window's worth of options. Each app window waits for at most one choice, so one app
never cancels another's. Its newer choice cancels the older, as do closing the resolver and
closing or reloading the window that asked, and a cancelled choice gives
`UserCancelledResolution`. Nothing else ends the wait: a user may take as long as they need. The
resolver page answers with the index of a choice it shows, through `answer_choice`, the one
command its window gets; an answer from the window of a choice no longer waiting is dropped.
The waiting lives in the Tauri adapter until the resolver becomes a module in M6.

Where a raised intent goes is decided apart from acting on it, so the rules are tested as a
property: a raise at no app goes where `findIntent` says it can, and a raise at an app never
reaches another.

- At no app: the options are those `findIntent` gives for the intent and context. None gives
  `NoAppsFound`. When all are one app's, the intent goes to its one running instance, or to a
  new one when none runs; otherwise the app gets the options. `raiseIntentForContext` does the
  same over every intent the manifest declares for the context, in manifest order, and offers
  `appIntents` when more than one intent has options. As with `findIntentsByContext`, an intent
  only listened for at run time declares no context types, so it is not offered.
- At `{appId}`: an app the manifest lacks gives `TargetAppUnavailable`. One that declares the
  intent for the context gets a new instance, as the reference agent does; otherwise
  `NoAppsFound`. For `raiseIntentForContext` it is the first intent the app declares for the
  context.
- At `{appId, instanceId}`: after the app check, an instance not connected as that app gives
  `TargetInstanceUnavailable`. It gets the intent when it listens for it, and otherwise once it
  does, when its app declares the intent for the context; otherwise `NoAppsFound`.
- A malformed context gives `MalformedContext` before any of these.

The handler gets an `intentEvent`, then the raiser its `intentResolution`. A raise waiting on a
handler shares `Limit::PendingDeliveries`, the 30 s wait and its launch rules with `open`, and
fails with `IntentDeliveryFailed`. The handler then owes the raiser a result, kept by the
event's UUID, which the agent picks, since apps pick request UUIDs. Only that handler can give
it; anyone else's is acknowledged and dropped. A private channel in the result admits the raiser
when the handler is a member. The result fails with `NoResultReturned` when the handler's page
goes (a close or a reload) or after 10 min; FDC3 sets no limit, and conformance needs more than
a minute. Nothing is owed to a raiser that has gone.

When the app that asked for an `open` or a raise goes (a close or a reload) before it is
answered, what it asked for still happens: the opened app gets its context, and the handler its
intent. Nothing answers the app, so a page that reloads never gets answers meant for the one
before it, and no result is owed. At most `Limit::PendingResults` results
are owed at once; a raise past that fails with `IntentDeliveryFailed`. The agent sends no
heartbeats, and ignores acknowledgements.

### Identity and lifecycle

- An instance's identity is the label of the calling window (`app:<key>:<instance>`), looked up
  in the window registry. A message's `meta.source` is never trusted. The preload can connect
  before the host reports the window open, so the lookup accepts windows that are still opening.
- A second connect from the same instance (a reload) first does what a close does: the instance
  leaves its private channels and drops its listeners.
- A closed window, or one that failed to open, disconnects its instance.
- The agent starts apps itself, for `open` and for an intent raised at an app with no instance
  running. It picks the new instance's id and hands the runtime a `Launch`, so what waits on
  the instance is tied to it before its window exists, and no report of the launch can race
  the instance connecting. The runtime opens the window under that id, and reports one it
  cannot open as a disconnect. A launch holds its place under `Limit::Windows` until then, so
  the agent never refuses the instance it launched. An instance id stays with its app: the
  agent refuses a connect under the id of another app's instance, connected or launched.
- An `open` is answered once its instance connects and, when it carries a context, once the
  instance listens for that type on no particular channel (as `fdc3.addContextListener`
  does). That listener then gets the context as a broadcast with a null `channelId`. An open
  still waiting 30 s after the request fails with `AppTimeout`, inside the proxy's 45 s wait
  for a launch; one whose instance closes or cannot start fails with `ErrorOnLaunch`. A reload
  keeps it waiting. At most `Limit::PendingDeliveries` answers wait at once. Time reaches the
  agent with every input, and as `Input::Tick`, which the Tauri adapter sends every 500 ms
  (`TICK`).
- `window.close()` does nothing in a Tauri webview, so the preload maps it to a `close_window`
  command that closes only the calling window. FDC3 apps, including the conformance suite's,
  close themselves this way. It works before the host reports the window open, and a window
  that closes first never counts as launched.

### Every app gets FDC3

`window.fdc3` is the standard contract between a desktop agent and its apps, so every app gets
it, and existing FDC3 apps and AppD records run unchanged. `qordia-permissions` grants a baseline
(`fdc3_connect`, `fdc3_post`, `fdc3_choose_intent`, `close_window`) to every app. Manifest
`permissions` keep guarding Qordia's own features (`apps.launch` now).

### Conformance

`pnpm conformance` runs the FINOS conformance suite, pinned to FDC3 tag `v2.2.3` (commit
`0d71e7f`), against the runtime. It drives the suite's runner through WebView2's DevTools
protocol, so it runs on Windows. WKWebView has no such protocol, so macOS runs it by hand.

## Consequences

- The runtime bundles Apache-2.0 code from FINOS (the agent proxy and its types). That licence
  is compatible with Qordia's.
- Upgrading FDC3 means copying the new schemas and bumping the pinned packages together.
- Generated FDC3 types follow typify's conventions, such as `Variant0` and `Variant1` for the
  generic response payload, whose alternatives FINOS leaves untitled.
- CI builds the WASM agent with `wasm-pack`, and runs the conformance suite on Windows.
