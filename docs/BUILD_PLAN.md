# Claude Code build plan: Qordia, a Tauri desktop interop platform

This plan is meant for Claude Code. It builds an open, developer-friendly alternative to Here (formerly OpenFin) and interop.io (Finsemble / Glue42) on Tauri 2 and FDC3 2.2.

Background and reasoning are in the plan doc: https://claude.ai/artifact/XRwePVonDqH2yvh8p9Rus6

## How to use this file

1. Create an empty repository and open Claude Code in it.
2. Save **Part A** as `CLAUDE.md` at the repo root. Claude Code reads it in every session.
3. Save **Part B** as `docs/ENGINEERING_STANDARDS.md`. CLAUDE.md points to it, and CI enforces it.
4. Save this whole file as `docs/BUILD_PLAN.md`.
5. Run the milestones in **Part C** one at a time. Paste the milestone's "Prompt" block into Claude Code. Start each prompt in plan mode (Shift+Tab) so you can review the plan before any code is written.
6. Only start the next milestone when every acceptance check on the current one passes, including the quality gates.

The product is **Qordia**. Use `qordia` for the CLI, crate and package names, `@qordia` as the npm scope, and `Qordia` in user-facing text. A good macOS bundle id is `dev.qordia.desktop` and the sign-in URL scheme is `qordia://`. Reserve the npm org, crates.io name and GitHub org, and check the domain and trademark before a public launch.

---

# Part A: CLAUDE.md

```markdown
# Qordia

An open-source desktop interop platform built on Tauri 2. It runs many web apps in native windows. It shares context and intents between them through FDC3 2.2. Developers extend it with modules written in TypeScript, Rust, or any language via a local bridge.

## Product principles
- Developer experience comes first. A web developer gets two linked apps running within 5 minutes of `npx create-qordia`.
- Follow standards before adding our own APIs. `window.fdc3` is pure FDC3 2.2, and existing FDC3 apps must run unchanged. Our extras live in `@qordia/platform`.
- Keep the kernel small. Everything beyond the kernel is a module on the public module API, including our own dock, notifications and launcher.
- Secure by default. Each app gets only the permissions its manifest declares. Refresh tokens never reach a webview.
- Windows is the first-class target, macOS second, Linux later.
- **Zero compile for app developers.** About 95% of developers never install Rust or a C++ toolchain and never compile anything. They install npm packages, the CLI downloads a signed prebuilt runtime, and an app is a manifest entry plus a URL or a static web bundle. Rust is only for core contributors and for optional native extensions.
- **Configure at run time, never at build time.** The same signed runtime binary runs any desk. Manifest, branding, modules and auth settings are read when the runtime starts, from a file path or a URL.

## Who builds what

| Audience | Share | What they touch | Toolchain |
|---|---|---|---|
| App developers | ~95% | `qordia.json` manifest, web apps (any framework), npm modules, `@qordia/*` SDKs, `@qordia/node` for backend services | Node.js only |
| Native extension authors | ~4% | Out-of-process extensions in any language (Rust, Go, .NET, Python), shipped as prebuilt binaries inside npm packages | Their own language |
| Core contributors | ~1% | Rust crates, runtime builds, custom runtimes with in-process Tauri plugins | Rust plus Tauri prerequisites |

## Engineering standards (mandatory)
Read docs/ENGINEERING_STANDARDS.md before writing code. In short:
- Rust follows NASA/JPL "Power of 10" rules, adapted for Rust. That means simple control flow and no recursion, every loop and queue bounded, functions of 60 lines or fewer, invariants asserted, and no unwrap, expect or panic outside tests. It also means no unsafe code and zero warnings.
- Architecture is hexagonal (ports and adapters). Domain crates are pure Rust with no Tauri, no I/O and no async runtime. Adapters implement ports. The shell is only a composition root.
- One source of truth for everything: JSON Schemas generate the types, and one crate owns each concept. Duplicate code blocks fail CI.
- `cargo xtask check` must pass before every commit.

## Architecture (do not change without an ADR in docs/adr/)

Dependency direction is strictly inward: `shell -> adapters -> runtime -> domain -> core`. Inner crates never import outer ones, and CI checks this.

Rust (`crates/`):
- `qordia-core`: shared primitives only. These are typed ids, bounded collections, the error model, `Clock` and `IdGen` ports, limits and assertion helpers. It has no domain logic.
- `qordia-types`: types generated from `schemas/`. It holds no hand-written logic.
- Domain crates. Each is pure, synchronous where possible, and defines its own ports as traits:
  - `qordia-manifest`: the platform manifest (`qordia.json`): parsing, checks with a JSON path and a fix for every problem, and the typed apps, workspaces and branding
  - `qordia-fdc3`: desktop agent (channels, intents, routing, resolution), with a `Transport` port
  - `qordia-windows`: window registry, geometry, monitor clamping, snapping maths, with a `WindowHost` port
  - `qordia-permissions`: manifest permissions to capability decisions
  - `qordia-auth`: token broker logic, scope checks, session policy, with `SecretStore` and `IdpClient` ports
  - `qordia-workspace`: snapshots, schema migrations, conflict policy, with a `StateStore` port
  - `qordia-modules`: module registry, contribution resolution, interceptor chain
- `qordia-runtime`: the application layer. It holds use cases (launch app, save workspace, sign in) and the internal event bus. It depends only on domain crates and their ports.
- Adapters. Each implements ports and holds no business rules:
  - `qordia-adapter-tauri`: `WindowHost` and `Transport` over Tauri IPC
  - `qordia-adapter-sqlite`: `StateStore`
  - `qordia-adapter-http`: remote `StateStore` and `IdpClient`
  - `qordia-adapter-keyring`: `SecretStore`
  - `qordia-adapter-bridge`: `Transport` over a local authenticated WebSocket (FDC3 Desktop Agent Communication Protocol), used by `@qordia/node` and out-of-process extensions
- `qordia-plugin-*`: thin Tauri plugins for features built into the official runtime (snapping, hotkeys, tray). Third parties do not need these; see "extension tiers" below.
- `xtask`: repo automation (`cargo xtask check`, codegen, dependency-direction check, release artifacts).

Apps and services:
- `apps/shell`: the Tauri 2 app, shipped as the signed prebuilt **Qordia runtime**. It is a composition root only: it builds adapters, injects them into the runtime and registers commands. It holds no logic and no customer-specific configuration. It reads the manifest at start-up (`--manifest <path|url>` or `qordia://launch?manifest=<url>`).
- `apps/launcher`: a tiny launcher that installs and selects side-by-side runtime versions, so each desk can pin `runtime.version` in its manifest.
- `services/state-server`: the reference central state service (axum plus Postgres). It reuses `qordia-types` and `qordia-workspace` so client and server share one conflict policy.

TypeScript (`packages/`):
- `protocol`: types generated from `schemas/`, plus the single IPC client (request/response, events, errors). Every other package uses it, and none talks to Tauri directly.
- `sdk-fdc3`: the preload script that injects `window.fdc3`. It is a thin mapping onto `protocol`.
- `platform`: the `@qordia/platform` API (windows, workspaces, state, notifications, auth, events).
- `module`: `defineModule()` plus the contribution-point types.
- `react`: hooks over `platform`.
- `testing`: an in-memory transport, so the SDK runs in Vitest without the shell. Prefer running the real `qordia-fdc3` compiled to WASM behind it, so there is no second agent implementation.
- `node`: `@qordia/node`, a standalone Node.js SDK for headless and backend services. It joins the desktop's FDC3 bus over the local bridge (broadcast, listen, raise and handle intents), and calls the state service and auth broker. It has the same API shape as the browser SDK and is built on `@qordia/protocol`.
- `cli`: the `qordia` CLI and `create-qordia`. It downloads, verifies and caches the prebuilt runtime, and never requires Rust.
- `runtime-<os>-<arch>`: platform packages (`@qordia/runtime-win32-x64`, `-win32-arm64`, `-darwin-universal`, `-linux-x64`) that carry the signed runtime binary as optional dependencies of the CLI, the same pattern esbuild uses. A direct download from release assets is the fallback.

Extension tiers (no tier requires recompiling the runtime):
1. Web modules: npm packages with a module manifest and a JS bundle, loaded at run time.
2. Out-of-process extensions: a prebuilt binary in any language, shipped in an npm package (with per-platform optional dependencies) and connected over the bridge.
3. In-process Tauri plugins: only for core contributors or companies building a custom runtime (documented, not the default path).

Other:
- `modules/*`: first-party web modules (dock, notification-center, launcher, intent-resolver, inspector). They use only public packages.
- `schemas/`: JSON Schemas for the manifest, module manifest, workspace snapshot and IPC messages. These are the single source of truth.
- `examples/*`: sample apps (blotter, chart, news) used by the tests and templates.

## Tech choices
- Rust stable, edition 2021 or newer, Tauri 2.x (pinned in Cargo.lock), serde, thiserror, tracing. tokio is used in adapters and the runtime only, never in domain crates.
- Codegen: `typify` (or `schemars` round-trip) for Rust, `json-schema-to-typescript` for TS.
- Auth: our own OpenID Connect client rules in `qordia-auth`, `jsonwebtoken`, `keyring-core`, and `tauri-plugin-deep-link` (ADR 0005).
- Official Tauri plugins: single-instance, window-state, updater, notification, deep-link, global-shortcut.
- TypeScript 5 strict, pnpm workspaces, tsup, Vite, Vitest, `@finos/fdc3` for types.
- Quality tools: clippy (pedantic plus selected restriction lints), rustfmt, cargo-deny, cargo-machete, cargo-llvm-cov, cargo-fuzz, proptest, miri (core and domain crates), eslint (strict-type-checked), prettier, jscpd. Releases use Changesets.

## Commands
- `pnpm i && pnpm build`: build all packages
- `pnpm dev`: run the shell with the example apps and hot reload
- `cargo xtask check`: run every quality gate (fmt, clippy, deny, machete, deps-direction, jscpd, tests, coverage thresholds)
- `cargo xtask codegen`: regenerate Rust and TS types from `schemas/`
- `pnpm test`: run Vitest; `cargo test --workspace` runs the Rust tests
- `pnpm conformance`: run the FDC3 conformance suite against the shell

## Working rules
- Work milestone by milestone from docs/BUILD_PLAN.md. Finish its acceptance checks and quality gates before moving on.
- Design first: show the ports (traits), schemas or .d.ts for approval before implementing.
- Protect the zero-compile path: any feature an app developer uses must work with the prebuilt runtime and Node.js only. If a design needs a runtime rebuild for app developers, stop and write an ADR.
- Before writing new code, search for an existing crate, port or helper that already does it. Extend it, never copy it.
- Write tests with every feature. Unit-test domain crates with fake adapters, and add property tests for anything with invariants.
- Review every step before committing it. Check the change for unused code, correctness, AI slop (filler comments, docs that restate the code, redundant config) and over-engineering (abstractions, options or APIs nothing uses yet). Use `/code-review` and `/simplify`, fix what holds up, and rerun the gates.
- Public API changes need an update to `docs/` and a changeset.
- Never commit secrets, tokens, certificates or real tenant IDs. Use `.env.example`.
- Do not use OpenFin, Here, io.Connect or Finsemble names or copy their APIs verbatim.
- Prefer small PR-sized commits with clear messages.
```

---

# Part B: docs/ENGINEERING_STANDARDS.md

```markdown
# Qordia engineering standards

These rules exist so the platform stays predictable, reusable and easy to review. They adapt NASA/JPL's "Power of 10" rules for safety-critical code (Gerard Holzmann, 2006) to Rust and TypeScript. Where a rule cannot be checked by a tool, code review enforces it.

## 1. Power of 10, adapted for Rust

| # | NASA rule | Qordia rule | Enforced by |
|---|---|---|---|
| 1 | Simple control flow; no goto, no recursion | No recursion (use explicit loops or work-lists). Nesting depth of 4 or less. Early returns over deep `if` chains. | clippy `excessive_nesting`, `cognitive_complexity` (threshold 15), review |
| 2 | Every loop has a fixed upper bound | Every loop over external input has an explicit bound from `qordia_core::limits`. Every channel and queue is bounded (never `unbounded_channel`). Retries have a maximum count and backoff. Every external `await` has a timeout. | review, `xtask` grep for `unbounded`, tests at the limits |
| 3 | No dynamic memory allocation after initialisation | Hard caps on sizes: context payload (1 MiB), listeners per channel, windows per app, modules, queue depths. Hot paths (message routing) reuse buffers and allocate within caps only. | `limits.rs`, tests that exceed every cap |
| 4 | Functions fit on one page | Functions of 60 lines or fewer, files of 400 lines or fewer, 7 parameters or fewer (use a struct beyond that). | clippy `too_many_lines = 60`, `too_many_arguments = 7`, `xtask` file-length check |
| 5 | At least two assertions per function | Make invalid states unrepresentable with validated newtypes ("parse, don't validate"). Assert remaining invariants with `debug_assert!` at function entry and exit in domain code. Use property tests (proptest) for every invariant. | review, proptest suites |
| 6 | Declare data at the smallest scope | Private by default, then `pub(crate)`, and `pub` only for the crate's intended API. No global mutable state: no `static mut`, and no lazy global singletons except tracing setup. | clippy `unreachable_pub`, review |
| 7 | Check every return value and parameter | No `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!` or unchecked indexing outside tests. All `Result`s are handled or propagated with context. `#[must_use]` on results and builders. `let _ =` only with a comment saying why. | clippy `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `todo`, `let_underscore_must_use` (deny) |
| 8 | Limit the preprocessor | No custom `macro_rules!` outside `qordia-core`, and none without an ADR. No own proc-macros in phase 1. Feature flags are additive, and every combination builds in CI. | review, `cargo hack --each-feature` |
| 9 | Restrict pointer use | `#![forbid(unsafe_code)]` in every crate. If FFI is ever needed, it lives in one adapter crate with an ADR and `// SAFETY:` comments. No `Rc<RefCell<_>>` graphs; prefer owned data and message passing. Trait objects only at port boundaries. | `forbid(unsafe_code)`, review |
| 10 | Compile with all warnings; use static analysis | Zero warnings (`-D warnings`). clippy pedantic plus the restriction lints above. cargo-deny (advisories, licences, bans, duplicate versions). cargo-machete (unused deps). miri on core and domain crates. cargo-fuzz on every parser (manifest, IPC messages, workspace snapshots). | CI, `cargo xtask check` |

Workspace lint configuration (root `Cargo.toml`):

    [workspace.lints.rust]
    unsafe_code = "forbid"
    missing_docs = "warn"
    unreachable_pub = "deny"

    [workspace.lints.clippy]
    pedantic = { level = "deny", priority = -1 }
    unwrap_used = "deny"
    expect_used = "deny"
    panic = "deny"
    todo = "deny"
    unimplemented = "deny"
    indexing_slicing = "deny"
    let_underscore_must_use = "deny"
    print_stdout = "deny"
    dbg_macro = "deny"
    too_many_lines = "deny"
    cognitive_complexity = "deny"
    excessive_nesting = "deny"

Thresholds (`clippy.toml`): `too-many-lines-threshold = 60`, `cognitive-complexity-threshold = 15`, `excessive-nesting-threshold = 4`, `too-many-arguments-threshold = 7`.

## 2. Architecture patterns

Use these patterns, and only these, unless an ADR says otherwise:
- **Hexagonal architecture (ports and adapters).** Domain crates define traits for what they need (ports). Adapters implement them. Swapping SQLite for Postgres, or Tauri IPC for WebSocket, touches only an adapter.
- **Dependency inversion and a single composition root.** Only `apps/shell` (and `services/state-server`) build concrete adapters and wire them together.
- **Functional core, imperative shell.** Domain logic is pure functions over data: inputs in, decisions and events out. Side effects happen in the runtime and adapters. This makes domain code deterministic and easy to test.
- **Commands and events.** Use cases are explicit command handlers (`LaunchApp`, `SaveWorkspace`, `RaiseIntent`). State changes are published as typed events on one internal bus.
- **Typed newtypes and state machines.** Use `AppId`, `InstanceId`, `ChannelId` and `Scope`, not bare strings. Lifecycles (window, session, sync) are explicit enums with transition functions, and illegal transitions are unrepresentable.
- **Errors.** Each crate has one `thiserror` error enum. The runtime maps errors to one public error model in `qordia-types`, shared by Rust and TS.

Avoid: inheritance-style trait hierarchies, service locators, global registries, "manager" god-objects, and generic abstractions with only one implementation (the exception is ports, which always have a fake for tests).

## 3. Reuse and no duplication

- **Single source of truth.** Schemas generate types for both languages. The IPC protocol is defined once in `schemas/ipc/` and consumed by `qordia-types` and `@qordia/protocol`.
- **One owner per concept.** Each concept (channel routing, conflict policy, scope checks, geometry) lives in exactly one crate. The client and the state server share `qordia-workspace`, and the SDK test agent shares `qordia-fdc3` (via WASM).
- **Rule of three.** Extract a shared helper on the third occurrence, into the crate that owns the concept, not into a generic `utils`.
- **Duplicate detection.** jscpd runs over Rust and TS in CI. Any clone of 8 lines or 60 tokens or more fails the build. Generated code is excluded.
- **No copy-paste between adapters.** Shared adapter behaviour (retry, timeout, backoff) lives once in `qordia-core`.

## 4. TypeScript equivalents

- `strict: true`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`.
- eslint `strict-type-checked`, with `no-explicit-any`, `no-floating-promises`, `max-lines-per-function: 60`, `complexity: 10`, `max-depth: 4` and `no-restricted-syntax` for recursion in SDK code.
- Validate every value crossing a boundary (IPC, manifest, storage) with validators generated from the same schemas.
- Packages depend only on `@qordia/protocol` for transport. No package imports Tauri directly except `protocol`.

## 5. Testing and coverage

- Domain crates: 90% or more line coverage, with property tests for every invariant and fuzz targets for every parser.
- Adapters: integration tests against real dependencies (SQLite file, mock OIDC server, Postgres in Docker).
- SDK: Vitest against `@qordia/testing`. Shell: end-to-end smoke tests on Windows and macOS.
- Every limit in `limits.rs` has a test that hits it and checks the typed error.

## 6. Definition of done (every PR)

- `cargo xtask check` and `pnpm lint && pnpm test` pass, with no new warnings.
- No new duplication reported by jscpd, and no dependency-direction violations.
- New ports have a fake adapter for tests. New limits have boundary tests.
- Public API changes have docs and a changeset. Architecture changes have an ADR.
```

---

# Part C: Milestones

Each milestone has a goal, the tasks, acceptance checks and a prompt to paste. Every milestone also has to pass the Part B definition of done. The effort figures are rough guesses for one engineer working with Claude Code.

## M0: Repository scaffold, quality gates and CI (about 3 to 4 days)

**Goal:** an empty monorepo with the full crate and package layout, every quality gate wired up, and a "hello" Tauri window building on Windows and macOS in CI.

Tasks:
- Set up a pnpm workspace and a Cargo workspace with every crate and package from CLAUDE.md as a stub, each with a one-line purpose in its README or `lib.rs` doc comment.
- Add workspace lints and `clippy.toml` exactly as in Part B, plus `#![forbid(unsafe_code)]` everywhere.
- Add `xtask` with `check` (fmt, clippy, cargo-deny, cargo-machete, file-length check, dependency-direction check, jscpd, tests, coverage thresholds) and `codegen` (schemas to Rust and TS types).
- Make the dependency-direction check fail if, for example, `qordia-fdc3` depends on `tauri`, `tokio` or any adapter crate.
- `qordia-core`: typed id newtype helper, bounded queue, `Clock` and `IdGen` ports with fakes, the error model, and `limits.rs`.
- `apps/shell`: a minimal Tauri 2 composition root that opens one window.
- GitHub Actions on windows-latest and macos-latest: install, `cargo xtask check`, `pnpm lint`, `pnpm test`, and `tauri build --debug`.
- A CI job uploads the runtime binary for each OS as a build artifact, so the distribution pipeline (M9) and the CLI (M8) have something to fetch from day one.
- Add Changesets, `.editorconfig`, `.env.example`, `docs/adr/0001-architecture.md` (hexagonal, crate layout, Power of 10), and an MIT or Apache-2.0 LICENSE (ask me which).

Acceptance:
- [ ] `pnpm dev` opens a window locally.
- [ ] CI is green on Windows and macOS.
- [ ] A deliberate `unwrap()` in a domain crate, a 61-line function, a copied 10-line block, and a `tauri` import in `qordia-fdc3` each fail `cargo xtask check` (prove it, then revert).

Prompt:
```
Read CLAUDE.md, docs/ENGINEERING_STANDARDS.md and docs/BUILD_PLAN.md. Do milestone M0 only. First propose the full file tree, the crate dependency graph, the xtask check steps and the CI workflow, and wait for my OK. Then implement it. Prove each quality gate fails on a deliberate violation, then revert the violation. Ask me which licence to use before adding one.
```

## M1: Manifest, window registry and app launching (about 1 week)

**Goal:** the runtime reads a `qordia.json` manifest and launches each app in its own window, with logic in domain crates and Tauri only in the adapter.

Tasks:
- Write `schemas/platform-manifest.v1.json`, covering platform info, apps (FDC3 AppD v2 fields plus `window`, `permissions` and `auth.scopes`), workspaces, modules, auth and state. Run `cargo xtask codegen` to generate the types.
- Manifest parsing goes in `qordia-types` (generated) plus a validation function. Errors give the JSON path and a fix hint. Add a fuzz target.
- `qordia-windows`: the registry state machine (instance id, appId, lifecycle) and the `WindowHost` port, with a fake.
- `qordia-permissions`: map manifest permissions to a capability decision (pure).
- `qordia-adapter-tauri`: implement `WindowHost` and generate a per-app Tauri capability from the permission decision.
- `qordia-runtime`: the `LaunchApp` and `CloseApp` command handlers, emitting `app.launched` and `app.closed`.
- Add a single-instance plugin and a tray menu with Quit and Show launcher, wired in the shell.
- The runtime takes its manifest at start-up: `--manifest <path|url>`, the `qordia://launch?manifest=<url>` protocol handler, or a `qordia.json` next to the binary. Nothing about apps, branding or permissions is compiled in.
- Apps are either a URL (remote or localhost) or a static web bundle folder referenced from the manifest and served by the runtime over a custom protocol.

Acceptance:
- [x] `examples/qordia.json` with 2 apps opens 2 windows.
- [x] The same runtime binary, unchanged, runs two different manifests with different apps and branding.
- [x] An app given as a static bundle folder (no dev server) loads and works.
- [x] A bad manifest prints an error naming the field and the fix.
- [x] A remote app cannot call any IPC command outside its capability (test it).
- [x] `qordia-windows` and `qordia-permissions` are tested with fakes only, with no Tauri in their dependency tree.

Prompt:
```
Do milestone M1. First show me schemas/platform-manifest.v1.json and the WindowHost port trait, and wait for my OK. Reuse FDC3 AppD v2 field names. Keep all decisions in domain crates; the Tauri adapter only translates.
```

## M2: FDC3 desktop agent and SDK injection (about 2 to 3 weeks)

**Goal:** apps talk through standard `window.fdc3`, the FINOS conformance tests pass, and there is exactly one agent implementation.

Tasks:
- Define the IPC messages in `schemas/ipc/` and generate `qordia-types` and `@qordia/protocol` from them.
- `qordia-fdc3` (pure, with a `Transport` port) implements:
  - user channels with the default 8 FDC3 colours, `joinUserChannel`, `getCurrentChannel` and `leaveCurrentChannel`
  - `broadcast` and `addContextListener`, with type filtering
  - app channels (`getOrCreateChannel`) and private channels
  - `raiseIntent`, `raiseIntentForContext`, `addIntentListener`, `findIntent`, `findIntentsByContext` and `IntentResult` handling
  - `open`, `findInstances`, `getInfo` and `getAppMetadata`
- Model routing as a pure function: `(state, message) -> (state, outgoing messages)`. Enforce the caps from `limits.rs` (payload size, listeners, pending intents).
- App identity comes from the window registry, never from the message.
- `qordia-adapter-tauri` implements `Transport` with Tauri `invoke` and `Channel`.
- `@qordia/protocol` is the one IPC client. `@qordia/sdk-fdc3` maps `window.fdc3` onto it and fires `fdc3Ready`.
- `@qordia/testing`: build `qordia-fdc3` to WASM behind an in-memory transport. If that proves impractical, write an ADR, and use the conformance suite to keep the two in sync.
- Include a minimal built-in intent resolver window. It becomes a module in M6.
- Wire the FINOS FDC3 conformance suite into `pnpm conformance` and CI.

Acceptance:
- [x] The blotter broadcasts `fdc3.instrument` and the chart updates.
- [x] `raiseIntent('ViewChart')` with 2 handlers shows the resolver.
- [x] The FDC3 2.2 conformance tests pass. Any failures are listed in docs/conformance.md with reasons.
- [x] Property tests cover routing (no message is delivered to an app outside its channel) and every cap has a boundary test.

Prompt:
```
Do milestone M2. First list every FDC3 2.2 API method and how each maps to an IPC message and a qordia-fdc3 function, and show me the Transport port. Wait for my OK. Keep qordia-fdc3 pure (no Tauri, no tokio). Then try compiling it to WASM for @qordia/testing so we have one agent implementation.
```

## M3: Platform SDK and React hooks (about 1 week)

**Goal:** a clean, typed `@qordia/platform` API plus React hooks, all on top of `@qordia/protocol`.

Tasks:
- `windows`: open, close, move, resize, focus, list and onEvent.
- `events`: subscribe to platform events.
- `app`: getManifest. `onSaveState` and `getSavedState` come with workspaces in M5.
- `@qordia/react`: `useFdc3Context(type)`, `useIntentListener(intent, handler)`, `useUserChannel()` and `useWindow()`. Hooks contain no logic beyond subscribing and unsubscribing.
- Map errors onto the one public error model from `qordia-types`.
- Generate API reference docs with TypeDoc.

Acceptance:
- [x] The example apps use only the public SDK.
- [x] 90% or more of the SDK has unit test coverage against `@qordia/testing`.
- [x] jscpd reports no duplication between packages.

Prompt:
```
Do milestone M3. Design the public API surface as .d.ts first and show me before implementing. Keep names short and consistent, every method async, and errors typed. No package may talk to Tauri except @qordia/protocol.
```

## M4: Authentication (about 2 weeks)

**Goal:** single sign-on through OIDC, with a token broker that hands apps scoped tokens.

Tasks:
- `qordia-auth` (pure) holds the session state machine (signed out, signing in, active, refreshing, locked, expired), scope checks against the manifest, the refresh schedule and session policy. It defines the `SecretStore` and `IdpClient` ports.
- `qordia-adapter-http` implements `IdpClient`: OIDC discovery, the authorization code flow plus PKCE, and token refresh. Use timeouts and bounded retries from `qordia-core`.
- `qordia-adapter-keyring` implements `SecretStore`. The refresh token lives only there.
- The shell handles the redirect by custom-scheme deep link (`tauri-plugin-deep-link`) and by localhost loopback (RFC 8252).
- Issuer discovery means Entra ID, Okta, Ping, Auth0 and Keycloak all work through config alone.
- SDK: `auth.getToken`, `auth.getUser`, `auth.signOut`, `auth.onSignOut` and `auth.onSessionChange`.
- Session policies: idle lock, forced re-auth, sign-out broadcast to every window, and a maximum session length from the manifest.
- Dev mode: `qordia dev` starts a local mock OIDC provider with test users (a maintained Rust or Node mock).
- Add a tracing redaction layer so tokens can never be logged.
- Write threat-model notes in docs/security/auth.md.

Acceptance:
- [x] Sign-in works against the mock provider and against one real tenant (Entra ID or Okta dev).
- [x] An app asking for an undeclared scope gets a typed `PermissionDenied` error.
- [x] No refresh token appears in any webview storage, IPC payload or log (add a test).
- [x] Sign-out closes or locks every app window.
- [x] The session state machine has property tests, and no illegal transition compiles.

Prompt:
```
Do milestone M4 (authentication). Begin with docs/security/auth.md and the qordia-auth ports and session state machine. Wait for my OK, then implement. Use well-maintained crates only and explain each choice.
```

## M5: State and layout management, with central storage (about 3 weeks)

**Goal:** workspaces (layouts plus app state) and shared live state, stored locally first and synced to an optional central state service, with one shared conflict policy.

Tasks:
- Schemas: write `schemas/workspace.v1.json`, covering windows, bounds, monitor id, app instances, channel membership and per-app state. Every snapshot carries `schemaVersion`.
- `qordia-workspace` (pure) owns:
  - snapshot building
  - forward migrations, as a list of pure functions, one per version
  - the conflict policy (default: newer revision wins for layouts, per-key last-writer-wins for state)
  - the startup lookup order (user's last session, then user default, then team default, then platform default)
  - the `StateStore` port
- `qordia-windows` owns monitor clamping. Reuse it on restore, and never re-implement geometry.
- Layouts API: `workspaces.save(name)`, `restore(name)`, `list()`, `delete(name)` and `setDefault(name)`, plus autosave every N seconds and restore of the last session at startup.
- App state: `app.onSaveState(() => state)` is captured into the snapshot, and `app.getSavedState()` returns it on restore.
- Shared live state: `state.get/set/delete/subscribe(key, { scope })` with the scopes `app`, `user`, `team` (read-only for users) and `machine`. Keys marked `sensitive` never leave the machine.
- `qordia-adapter-sqlite` implements a local `StateStore`.
- `qordia-adapter-http` implements a remote `StateStore`:
  - HTTPS with the bearer token from the M4 broker
  - ETag / If-Match optimistic concurrency
  - a bounded offline queue with retry
  - an optional SSE or WebSocket stream for live updates
- `services/state-server` (axum plus Postgres) reuses `qordia-types` and `qordia-workspace`. It has an OpenAPI 3.1 spec in `schemas/state-api.yaml`, per-user isolation, size limits from `limits.rs`, and a Dockerfile and docker-compose. `qordia dev --state-server` starts it.
- Manifest: a `state` section with `local.autosaveSeconds`, `remote.url`, `remote.live` and `defaults.workspace`.

Acceptance:
- [ ] Save, quit, relaunch and restore reproduces the windows, channels and app state.
- [ ] A layout saved on machine A restores on machine B for the same user.
- [ ] Two writers on the same layout produce a conflict that resolves per policy, with property tests on the policy.
- [ ] Offline edits sync once the server is reachable again, and the offline queue respects its cap.
- [ ] Unplugging a monitor never places a window off-screen.
- [ ] A `sensitive` key never appears in server requests (test it).
- [ ] The client and the server use the same `qordia-workspace` code (jscpd and dependency check prove no copy).

Phase 2 (not in this milestone): admin publishing of team layouts, layout locking, version history and rollback, and an audit trail UI.

Prompt:
```
Do milestone M5 (state and layout management). First show me: the workspace snapshot schema, the StateStore port, the migration design, state-api.yaml and the conflict policy. Wait for my OK. Then build qordia-workspace, then the SQLite adapter, then the HTTP adapter, then the reference server reusing the same domain crate.
```

## M6: Module system and first-party modules (about 3 weeks)

**Goal:** a VS Code-style module system. The dock, notification center, launcher and intent resolver are rebuilt as replaceable modules.

Tasks:
- Write `schemas/module-manifest.v1.json`, with id, version, `engine` semver range, permissions and `contributes`. Contribution kinds are dock items, commands with hotkeys, settings, intents, notification actions and interceptors.
- `qordia-modules` (pure) owns:
  - the module registry and engine-range compatibility
  - contribution resolution (merging, conflicts, ordering)
  - the interceptor chain, with a fixed maximum length and a per-interceptor timeout so a slow module cannot block the bus
- `@qordia/module`: `defineModule({ activate(ctx), deactivate() })`. `ctx` gives typed access to dock, notifications, windows, events, auth and settings, each limited by the module's permissions via `qordia-permissions`.
- Module host (runtime plus adapter): load web modules at run time from installed npm packages, local paths or URLs listed in `qordia.json` under `modules`. Run each in a webview and hot reload in dev. A module is a module manifest plus a prebuilt JS bundle, so using one never needs a build step.
- Build the first-party modules on public packages only:
  - `intent-resolver`: replaces the M2 built-in resolver
  - `notification-center`: toasts plus a history panel, action buttons that raise intents, and an OS toast fallback
  - `dock`: a top or side bar with pinned apps, running apps and the channel picker
  - `launcher`: a Ctrl+Space command palette that searches apps, workspaces and commands
  - `inspector`: a dev-only view of live windows, channels, contexts, intents and module activity
- Shared UI pieces (list, search box, toast) live once in a `modules/ui-kit` package.
- Replaceability: setting `modules.dock` to another package swaps the dock with no kernel change.

Acceptance:
- [ ] The dock, notifications and launcher work as modules. Removing one from the manifest removes it cleanly.
- [ ] A sample third-party module (`examples/modules/audit-log`) logs every broadcast through an interceptor.
- [ ] Each module that is denied a permission gets a clear error.
- [ ] No first-party module imports anything that is not public, and jscpd finds no duplication across modules.

Prompt:
```
Do milestone M6. Start with the module manifest schema, the qordia-modules API and the ModuleContext .d.ts, and get my OK. Then build the module host, then each first-party module in this order: intent-resolver, notification-center, dock, launcher, inspector. Use the same public API a third party would.
```

## M7: Local bridge and Node.js SDK (about 2 weeks)

**Goal:** backend services, scripts and out-of-process extensions in any language join the desktop bus, with `@qordia/node` as the first-class client. No compiling is needed to use it.

Tasks:
- `qordia-adapter-bridge`: a second `Transport` for the same `qordia-fdc3` agent, over a localhost WebSocket. It speaks FDC3 Desktop Agent Communication Protocol messages defined in `schemas/ipc/`, with no second message format.
- Bridge security: listen on loopback only. Clients authenticate with a one-time token the runtime writes to a user-only file (or passes to processes it launches). Every client gets an app identity from the manifest and the same permission checks as a webview. Connection and message caps come from `limits.rs`.
- `@qordia/node`, built on `@qordia/protocol`:
  - `connect({ appId })` finds the running desk automatically
  - the full FDC3 API (`broadcast`, `addContextListener`, `raiseIntent`, `addIntentListener`, channels)
  - `state` and `auth.getToken(scope)`
  - automatic reconnect with bounded backoff
  - typed errors identical to the browser SDK
- Out-of-process extensions: a manifest entry `extensions[]` with `{ "package": "@acme/excel-bridge" }`. The runtime starts the extension's prebuilt binary (resolved from its npm platform package), supervises it, and restarts it within a capped retry budget.
- Templates for out-of-process extensions in Node (no compile), Rust and .NET. Rust and .NET templates include a CI workflow that publishes prebuilt binaries as per-platform npm packages, so users of the extension never compile.
- Headless mode: `qordia-runtime --headless --manifest ...` runs the agent and bridge without windows, for CI and backend integration tests.

Acceptance:
- [ ] A Node script with only `npm i @qordia/node` broadcasts a context that a desktop app receives, and handles an intent raised from a desktop app.
- [ ] A client without a valid token, or asking for a permission not in its manifest entry, is rejected with a typed error (test it).
- [ ] An extension installed with `npm i` (prebuilt binary, no toolchain) is started, supervised and restarted by the runtime.
- [ ] The FDC3 conformance suite passes over the bridge transport as well as over Tauri IPC.

Prompt:
```
Do milestone M7 (bridge and Node.js SDK). First show me the bridge handshake and token design, the @qordia/node .d.ts, and how extension binaries are resolved from npm platform packages. Wait for my OK. Reuse qordia-fdc3 and @qordia/protocol; do not create a second message format or agent.
```

## M8: Zero-compile CLI and templates (about 2 weeks)

**Goal:** the 5-minute developer experience with Node.js only. No Rust, no C++ build tools and no compile step for app developers.

Tasks:
- `npx create-qordia@latest my-desk` creates a `qordia.json` manifest, 2 linked sample apps (React, Vue, Svelte or vanilla) and a `package.json` with `@qordia/cli` as a dev dependency.
- Runtime acquisition:
  - the CLI depends on `@qordia/runtime-<os>-<arch>` optional packages, so npm installs only the matching signed binary
  - if those are unavailable (for example `--no-optional` or a locked-down registry), fall back to downloading from the release URL or an internal mirror set by `QORDIA_RUNTIME_MIRROR`
  - verify the checksum and signature, and cache per version in the user cache folder
  - honour `runtime.version` from the manifest
- `qordia dev`: start the cached runtime with the manifest, start Vite for local apps and modules with hot reload, and open the inspector. It never invokes cargo.
- `qordia add app <name>` and `qordia add module <name>` (web module), and `qordia add extension <name> --node | --rust | --dotnet` (out-of-process).
- `qordia validate`: manifest and module checks with file, line and fix.
- `qordia package` with two modes, neither of which compiles:
  - **Shared runtime (default, like OpenFin):** publish `qordia.json` and the static app bundles to any web server. Users with the Qordia runtime installed open `qordia://launch?manifest=<url>`. The CLI prints the link and a desktop shortcut file.
  - **Branded installer:** copy the prebuilt runtime, apply name and icon (Windows resource editing via a Node library such as rcedit, macOS `Info.plist` and `.icns`), embed `qordia.json` and app bundles as resources, and produce an MSI/NSIS or DMG with downloadable tooling. Re-signing with the customer's certificate is a documented, optional step.
- `qordia doctor`: checks Node, WebView2, the runtime cache, signatures and manifest validity. It never asks for Rust unless the user works on a Rust extension.
- Every error message names the problem, the file and line, and the fix, with a docs link.
- Templates are generated from one source per framework, with no hand-copied variants.

Acceptance:
- [ ] CI job on clean Windows and macOS runners **with no Rust toolchain on PATH** (assert `cargo` is absent) runs `npx create-qordia`, `qordia dev` (smoke), and both `qordia package` modes successfully.
- [ ] Timed on a clean Windows machine with only Node.js: create to two linked apps running in under 5 minutes.
- [ ] A tampered runtime download fails signature verification with a clear error.
- [ ] `qordia add extension --node` produces a working extension with no compile step.

Prompt:
```
Do milestone M8 (zero-compile CLI). Write the CLI in TypeScript (commander or citty) as small command handlers over shared services (runtime resolver, config, process runner, template engine), with no duplicated logic between commands. First show me the runtime resolution and verification design and the two packaging modes, and wait for my OK. Add the no-Rust CI job before implementing features.
```

## M9: Distribution, updates and docs (about 2 to 3 weeks)

**Goal:** signed prebuilt runtimes that a pilot customer can install and update, and docs that only ever ask app developers for Node.js.

Tasks:
- Release pipeline (tag-triggered):
  - build the runtime and launcher for win32-x64, win32-arm64, darwin-universal and linux-x64
  - sign them: Authenticode on Windows, notarisation on macOS
  - publish checksums and an SBOM
  - publish to GitHub Releases and as `@qordia/runtime-*` npm packages with npm provenance
  - CI secrets only; never commit certificates
- Shared runtime installer: a per-user and a machine-wide MSI on Windows and a PKG on macOS. It installs the launcher, registers `qordia://`, and supports Fixed Version WebView2 and admin config (registry or config file path).
- Side-by-side runtimes: the launcher keeps several runtime versions and starts the one a manifest pins, with a fallback rule and a cleanup policy.
- Updates: the runtime self-updates via the Tauri updater plugin (stable and beta channels, per-deployment pin, rollback). Desks update by changing the manifest and app bundles on the server, with no reinstall.
- Logging to a rotating file, with a redacted "collect diagnostics" command.
- A docs site (Docusaurus or VitePress):
  - quick start (Node.js only)
  - FDC3 recipes
  - the module guide and extension guide
  - the `@qordia/node` guide
  - the auth and state guides
  - a manifest reference
  - deployment (shared runtime vs branded installer)
  - engineering standards and the contributor guide (the only page that mentions Rust setup)

Acceptance:
- [ ] A tagged release publishes signed binaries to GitHub Releases and npm, and `npx create-qordia` picks them up on a clean machine.
- [ ] A silent MSI install works for all users. A runtime update from N to N+1 applies, and rollback works.
- [ ] Two desks pinned to different runtime versions run side by side.
- [ ] The quick start is tested in CI on runners with no Rust toolchain.

Prompt:
```
Do milestone M9. List the secrets and certificates CI needs and where I must add them; never generate or commit real ones. Then build the release pipeline, installers, launcher version selection, updater and docs site.
```

---

# Part D: Later milestones (phase 2 and 3)

Start these only after a pilot:
- **More language SDKs:** .NET, Python and Java clients for the M7 bridge, generated from the same `schemas/ipc/`.
- **AI:** a built-in MCP server that exposes intents and app methods as permissioned tools. It is an adapter over the runtime, using the same permission checks.
- **Browser agent:** the same SDK running against an FDC3 2.2 browser-resident agent (evaluate FINOS Sail `@finos/sail-desktop-agent`, or ship `qordia-fdc3` as WASM).
- **Window management:** snapping, docking groups and tabbed windows. The maths goes in `qordia-windows`; Tauri multi-webview is still `unstable`, so spike it first.
- **Enterprise auth:** Windows integrated auth (Kerberos), client certificates and mTLS, and multiple profiles.
- **Admin:** a remote app directory and config server.
- **Excel:** an Excel adapter.
- **Migration:** shims for common Here / OpenFin and io.Connect calls, in a separate package.

# Tips for running this with Claude Code

- Keep each session to one milestone. Run `/clear` between milestones; CLAUDE.md, the standards and this plan carry the context.
- Ask for the design (ports, schema, .d.ts or ADR) first, and approve it before any code. This catches most wrong turns cheaply.
- After each milestone, ask: "Run all acceptance checks and `cargo xtask check` for M<n>, report pass or fail with evidence, and update docs/BUILD_PLAN.md checkboxes."
- Use `/code-review` and `/simplify` before merging each milestone branch. `/simplify` is good at spotting duplication and over-abstraction.
- Things Claude Code cannot do for you: signing certificates, Apple and Microsoft accounts, a real identity provider tenant, and testing on physical multi-monitor setups.
