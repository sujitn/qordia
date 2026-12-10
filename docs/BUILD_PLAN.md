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
7. **Added 3 Dec 2026, after M4:** enterprise milestones E1 to E12 now sit between the M milestones, in the order given at the top of Part C. M0 to M9 are unchanged. Part A below is the original CLAUDE.md. The repo's `CLAUDE.md` was updated on the same day for FDC3 3.0 and the E milestones (see `plans/CLAUDE.md`); where they differ, the repo's `CLAUDE.md` wins.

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

## Execution order (updated 3 Dec 2026, after M4)

M0 to M4 are done. Enterprise milestones E1 to E12 were added after the enterprise readiness review (https://claude.ai/artifact/TpfpPRTTWPL3c4D6bifSqX). They sit below in the order they run. No M milestone was changed.

| Order | Milestone | Needs first | Rough effort |
|---|---|---|---|
| 1 | E1: FDC3 3.0 upgrade | M4 | 1.5 to 2 weeks |
| 2 | E8: Security response, support and LTS | nothing (process work, can run alongside others) | a few days, plus a pen test |
| 3 | E2: Machine policy, trusted manifests and modules | M3 (module checks need M6) | 1.5 weeks |
| 4 | E3: Corporate network and identity | M4 | 1.5 to 2 weeks |
| 5 | E4: Audit, telemetry and diagnostics | M4 | 2 to 3 weeks |
| 6 | M5: State and layout management | M4 | 3 weeks |
| 7 | E12: Pluggable storage with no Rust | M5 | 2 to 3 weeks |
| 8 | M6: Module system and first-party modules | M5 | 3 weeks |
| 9 | E5: Theming and customisation | M6 for module parts | 2 to 3 weeks |
| 10 | E6: Data protection, isolation and RBAC | M5, M6, E2 | 2 weeks |
| 11 | E9: Resilience, multi-monitor, VDI and accessibility | M6 | 2 weeks |
| 12 | M7: Local bridge and Node.js SDK | M6 | 2 weeks |
| 13 | M8: Zero-compile CLI and templates | M7 | 2 weeks |
| 14 | M9: Distribution, updates and docs | M8 | 2 to 3 weeks |
| 15 | E7: Updates, supply chain and WebView2 governance | M9 (CI parts can start earlier) | 1.5 weeks |
| After the pilot | E11: Coexistence, .NET client and procurement pack | E1, M7 | 2 weeks |
| Only if needed | E10: Optional FDC3 2.x compatibility package | E1 | 1 week |

Only E1 has to run before M5. E2 to E4 are placed before M5 because what they need is already done, but they can move later if the pilot needs M5 sooner.

Rules for every E milestone:
- **Managed by default.** Machine policy beats the manifest (E2). Any new setting is checked against policy before use.
- **New domain crates stay pure**, like the existing ones: `qordia-policy` (E2), `qordia-audit` (E4), `qordia-theme` (E5). Each defines its ports and ships fakes.
- **New ports:** `PolicySource` (E2), `AuditSink` and `Telemetry` (E4), `ThemeSource` (E5).
- **One HTTP client builder** for proxies, CAs and mTLS (E3), reused by every adapter that makes network calls.
- **Zero compile still holds.** Policy, themes, storage providers and customisation are data, config or Node packages. Nothing in an E milestone needs an app developer to install Rust.
- An E milestone may change code that earlier milestones wrote, but never their acceptance checks: those must still pass.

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

## E1: FDC3 3.0 upgrade (run now, between M4 and M5; about 1.5 to 2 weeks)

**Goal:** move the finished M2 agent and SDK from FDC3 2.2 to FDC3 3.0 now, before M5 (workspaces), M6 (modules) and M7 (bridge and Node SDK) build on them. Those milestones are then built on 3.0 from the start, with nothing to migrate later.

FDC3 3.0 was released on 26 Oct 2026.

### Decision: 3.0 only, no 2.2 support kept (recommended)

Do not keep a 2.2 agent, a 2.2 API facade or a 2.2 conformance gate.

- **Nobody runs Qordia yet.** The only code calling `window.fdc3` is our own examples and modules, and this milestone updates them.
- **3.0 is mostly additive.** A 2.x app that only uses non-deprecated APIs should need few or no changes. What breaks is the functions deprecated since 2.0 and removed in 3.0, and code that relied on the old handler metadata shape.
- **A facade costs forever.** It is a second API surface to test and document, and a second conformance run in CI.
- **It can come back on demand.** If a pilot customer brings 2.x apps that call removed functions, E10 adds an optional `@qordia/fdc3-compat-2` package. The SDK split in this milestone leaves the hook for it, so dropping 2.2 now is reversible.

This changes one product promise: "`window.fdc3` is pure FDC3 2.2, and existing FDC3 apps must run unchanged" becomes "`window.fdc3` is pure FDC3 3.0. FDC3 3.0 apps, and 2.x apps that use no APIs removed in 3.0, run unchanged." `CLAUDE.md` already carries the new promise (updated on 3 Dec 2026), and E1 writes `docs/adr/0006-fdc3-3.md` to record the decision.

### Reference: what FDC3 3.0 changes

From the v3.0 release notes and the FINOS 3.0 blog post. Items marked *verify* should be checked against the spec during the design step of this milestone.

**Context metadata (biggest change)**
- `ContextMetadata` replaces the optional `OriginatingAppMetadata` and is passed to every `ContextHandler` and `IntentHandler`.
- The agent MUST set `source` and `timestamp`. `traceId` is required. The agent MUST forward app-supplied `traceId`, `signature`, `antiReplay` and `custom` unchanged.
- New optional `metadata` argument (`AppProvidableContextMetadata`) on `broadcast`, `open`, `raiseIntent` and `raiseIntentForContext`. On the wire it must be omitted when absent, never sent as `{}`.
- New `Channel.getCurrentContextWithMetadata()`, the `ContextWithMetadata` type, and `IntentResolution.getResultMetadata()`. An `IntentHandler` may return `ContextWithMetadata`.
- `getCurrentContextResponse` invariant: context and metadata are both present or both null.

**Channels**
- `Channel.clearContext()`, the `contextCleared` event (with `channelId` in its details), and DACP `clearContextRequest`, `clearContextResponse` and `contextClearedEvent`. `getCurrentContext` returns null for a cleared type.
- `addContextListener` accepts an array of context types. An empty array or non-string element rejects with `ChannelError.InvalidArguments`.
- Clarified ordering of `userChannelChanged` after `joinUserChannel`, and of `PrivateChannel.disconnect()` events.

**Intents and apps**
- `newInstance` option on `raiseIntent` and `raiseIntentForContext`: `true` forces a new instance; `false` requires an existing one, else `ResolveError.TargetInstanceUnavailable`.
- `raiseIntent` context is optional; the agent substitutes `fdc3.nothing`.
- `addIntentListener` rejects with `ResolveError.IntentListenerConflict` for an unfiltered listener or overlapping context types.
- New `fdc3.close()` with DACP `closeRequest` and `closeResponse`, and a `CloseError` enum.
- `fdc3.open` always waits for FDC3 initialisation; a non-FDC3 app rejects with `OpenError.ApiTimeout`.
- New `StartPayment` intent and `fdc3.payment` context; `classification` on `fdc3.instrument`.

**App Directory**
- AppD v1 routes and schemas removed. Records gain an `fdc3Version` semver range. *Verify* whether `name` and `customConfig` are removed or only deprecated on `BaseApplication`.

**Removed**
- API functions deprecated across 2.0 to 2.2 are removed (#1928). *Verify the exact list.* It most likely covers the old channel names (`getSystemChannels`, `joinChannel`), the string-name forms of `open` and `raiseIntent` targets, the single-argument `addContextListener(handler)`, and the 2.2-deprecated `PrivateChannel.onAddContextListener`, `onUnsubscribe` and `onDisconnect`.

**Experimental (do not build into the agent core)**
- Security and Identity: signed contexts (detached JWS in `signature` plus `antiReplay`), encrypted payloads (JWE), symmetric key exchange, the `GetUser` intent and `fdc3.security.*` contexts, and the `@finos/fdc3-security` library. The trust model treats the Desktop Agent as an untrusted intermediary that only forwards security metadata unchanged.
- Agent Bridging 3.0 is still marked experimental.

**Tooling**
- `@finos/fdc3` and `@finos/fdc3-schema` export the DACP and WCP message types (`BrowserTypes`, `BrowserTypesValidation`, and the Bridging equivalents).
- Versioned conformance runners per spec version, with new tests such as `ACClearContext1/2`, `UCClearContext1/2`, `fdc3.intentListenerConflict` and the `RaiseIntent…Instance…` set.
- Node 22 or later is required by the FDC3 packages.
- Expected in 3.1, not 3.0: a Java binding and a WebSocket Connection Protocol.

### Tasks

1. **Report first.** List what M2 built: hand-written or vendored message schemas, where context metadata is created, every deprecated or removed FDC3 call in our code, and which conformance tests run today.
2. **Vendor the FINOS 3.0 schemas.** Copy the `@finos/fdc3-schema` 3.0.x JSON Schemas into `schemas/ipc/fdc3/` at a pinned version with a checksum, and replace any hand-written FDC3 message schemas. Qordia's own platform messages move to `schemas/ipc/qordia/`. Regenerate Rust and TS types.
3. **One codec.** All mapping between wire messages and domain types lives in one module, used by the Tauri transport now and by the bridge transport in M7.
4. **Agent features in `qordia-fdc3`:** `ContextMetadata` on every delivery; the optional `metadata` argument on `broadcast`, `open`, `raiseIntent` and `raiseIntentForContext`; `getCurrentContextWithMetadata` and `getResultMetadata`; `clearContext` and the `contextCleared` event; array context listeners; `newInstance`; optional `raiseIntent` context; intent listener conflict rules; and `close`. Routing stays one pure function `(state, message) -> (state, outgoing)`.
5. **Metadata rules.** A `DeliveryMetadata` value in `qordia-fdc3` fills `ContextMetadata`: `source` from the window registry (never from the message), `timestamp` from the `Clock` port, and a `traceId` from the `IdGen` port when the app supplies none (*verify* in the spec). App-supplied `traceId`, `signature`, `antiReplay` and `custom` are forwarded byte-for-byte.
6. **Remove the removed APIs.** Take out every function 3.0 removed from the agent and SDK. Update examples, templates and docs. Add an eslint rule that bans the removed names in first-party code.
7. **SDK.** Split `@qordia/sdk-fdc3` into `core/` (calls `@qordia/protocol`) and `api/v3.ts` (builds `window.fdc3`), so a compat package can add another API shape later without touching `core/`. `getInfo()` reports 3.0. `@qordia/react`: `useFdc3Context` returns `{ context, metadata }`; add `useClearContext()`.
8. **Testing agent.** Rebuild the WASM `qordia-fdc3` behind `@qordia/testing` for 3.0.
9. **Caps.** Metadata counts toward the 1 MiB payload cap. Add caps for the number of types in one `addContextListener` array and for pending `close` requests, each with a boundary test.
10. **Manifest.** App records follow AppD 3.0, including the `fdc3Version` range. *Verify* whether `name` and `customConfig` were removed or only deprecated on `BaseApplication`, and keep the manifest backward compatible for existing `qordia.json` files.
11. **Conformance.** The FINOS 3.0 conformance runner replaces the 2.2 runner in `pnpm conformance` and CI.
12. **Node 22 or later** for every package and the CLI, since the FDC3 3.0 packages require it.
13. **Experimental parts stay out.** Do not build the Security and Identity features (signing, encryption, `GetUser`) into the agent. The agent only forwards their metadata unchanged. Helpers on `@finos/fdc3-security` can come later.
14. **Docs:** "FDC3 3.0 in Qordia", including what changed for app developers coming from 2.x.

### Acceptance
- [x] FDC3 3.0 conformance passes over Tauri IPC. Any failures are listed in `docs/conformance.md` with reasons.
- [x] FDC3 message types are generated from the vendored, checksummed FINOS schemas; none are hand-written.
- [x] Every delivered context carries `ContextMetadata`. A spoofed `source` in an incoming message is ignored (test it).
- [x] `signature`, `antiReplay` and `custom` are forwarded unchanged (property test).
- [x] `clearContext` fires `contextCleared` only to listeners on that channel.
- [x] Intent listener conflicts reject with `IntentListenerConflict`; `newInstance: false` with no running instance rejects with `TargetInstanceUnavailable`.
- [x] Every new cap has a boundary test.
- [x] The blotter and chart examples work on 3.0, and the eslint rule fails on a removed FDC3 call (prove it, then revert).
- [x] M0 to M4 acceptance checks and `cargo xtask check` still pass.

### Prompt
```
Do enterprise milestone E1 (FDC3 3.0 upgrade) from docs/BUILD_PLAN.md. It runs between M4 and M5. We are dropping FDC3 2.2 support: there is no 2.2 agent, facade or conformance gate.
First, without changing code:
1) report what M2 built (schemas, where metadata is created, every deprecated or removed FDC3 call in our code, current conformance results);
2) list every FDC3 3.0 API method and DACP message that is new, changed or removed versus 2.2 (check the FINOS v3.0 release notes and spec), and the qordia-fdc3 and SDK change for each;
3) show the plan for vendoring @finos/fdc3-schema 3.0 into schemas/ipc/fdc3/, the codec module, the DeliveryMetadata rules and the sdk-fdc3 core/ and api/v3.ts split;
4) draft docs/adr/0006-fdc3-3.md (0006 is the next free ADR number). CLAUDE.md already targets FDC3 3.0; do not edit it or docs/BUILD_PLAN.md.
Wait for my OK. Then implement. Keep qordia-fdc3 pure (no Tauri, no tokio), rebuild it to WASM for @qordia/testing, and switch pnpm conformance and CI to the FDC3 3.0 runner. Do not build the experimental Security and Identity features.
```

### Later main-plan milestones

Run M5 to M8 with their original prompts. The "FDC3 3.0 in later milestones" section of `CLAUDE.md` tells Claude Code what changes for each of them (workspace metadata in M5, resolver rules in M6, the bridge and Node SDK in M7, templates in M8).

## E8: Security response, support and LTS (no dependency; start now)

Mostly process and documents, so it can run alongside any milestone.

Tasks:
- `SECURITY.md` with a security contact and disclosure policy, GitHub private vulnerability reporting, security advisories with CVE IDs, and fix targets (proposal: critical 7 days, high 30 days, medium next minor release).
- ADR `docs/adr/NNNN-versioning-and-support.md`, using the next free number in docs/adr/: semver for runtime and packages, an LTS line every 12 months with 18 months of security fixes (proposal), manifest schema compatibility rules, and a 2-release deprecation window. Never promise longer than Tauri, Rust and WebView2 support allows.
- LTS branch and backport process (once M9 releases exist). Publish the support matrix on the docs site.
- EU Cyber Resilience Act readiness runbook. Reporting has applied since 11 Sept 2026: a 24-hour early warning and a 72-hour notification for actively exploited vulnerabilities. The wider duties, including a stated support period, apply from 11 Dec 2027.
- Whole-platform threat model in `docs/security/threat-model.md`, extending the M4 auth notes, reviewed at the end of every milestone.
- A third-party penetration test before GA.

Acceptance:
- [ ] A test advisory runs end to end in a private fork: report, fix, CVE request, release, advisory published.
- [ ] The support matrix page lists every supported runtime line with its end date.

## E2: Machine policy, trusted manifests and modules (needs M3; module checks need M6; about 1.5 weeks)

**Goal:** IT can lock down what users run through GPO, Intune or Jamf, and a `qordia://` link can no longer launch an untrusted manifest.

Design:
- New domain crate `qordia-policy` (pure). It owns the policy schema, the precedence rule and decisions such as "is this manifest origin allowed".
- Precedence, highest first: **machine policy** > **user policy** (both from GPO or MDM) > **signed manifest** > **user settings**. A lower level can only narrow what a higher level allows.
- `PolicySource` port with adapters: Windows registry (`HKLM\Software\Policies\Qordia`, `HKCU\…`), macOS managed preferences (`/Library/Managed Preferences/dev.qordia.desktop.plist`), Linux `/etc/qordia/policy.json`, and a fake.
- First policy keys: `AllowedManifestUrls`, `ManifestSigningKeys`, `RequireSignedManifest`, `AllowedRuntimeVersions`, `AllowedModuleRegistries`, `AllowedModules`, `DevToolsEnabled`, `UpdateMode` (`self`, `managed`, `off`), `UpdateChannel`, `UpdateMirrorUrl`, `TelemetryMode`, `TelemetryEndpoint`, `AuditSinks`, `BridgeEnabled`, `ProxyMode`, `CustomCAs`, `LockedSettings` (E5) and `DataProtection.*` (E6).
- Manifest trust: accepted only from a place in `AllowedManifestUrls`, or with a detached signature (JWS) from a key in `ManifestSigningKeys`. With no policy at all (developer machines), any manifest opens with an "unmanaged" banner.
- Module, extension and theme trust (after M6): entries must pin an exact version and an integrity hash (`sha512-…`, the npm format). The module host refuses a hash mismatch or a registry outside `AllowedModuleRegistries`.
- `schemas/policy.v1.json` is the single source of truth. Codegen produces ADMX/ADML templates and a macOS `.mobileconfig` sample from it.
- CLI: `qordia manifest sign` and `qordia validate --policy <file>`.
- **From E12 (tracked TODO):** policy sets and locks `state.local.mode`, which gains `off` (no local store at all), and locks the `state.remote` URLs so users cannot redirect their data. Done in E2 as `StateLocalMode` (`cache` or `memory`) and `AllowedStateServices`; `off` moves to E6.
- **Found in the E2 review (from M6):** a package planted in a `node_modules` folder above a local desk can run in place of the runtime's own copy. Moved to E6, which tracks it.

Acceptance:
- [x] With `RequireSignedManifest`, an unsigned or wrongly signed manifest is refused with a clear error; a signed one opens.
- [x] A `qordia://` link to a non-allowed origin is refused.
- [x] A user setting cannot re-enable dev tools that machine policy disabled (property test on precedence).
- [x] The generated ADMX template imports into the Group Policy editor. Imported by hand on Windows 11 (8 Dec 2026). With "Open only signed desks" set there, the real runtime refused an unsigned desk and opened it once signed by `qordia manifest sign`. `cargo xtask check codegen` checks the files against Microsoft's ADMX schemas.
- [x] After M6: a module with a changed tarball fails to load.

Left open when E2 was done (8 Dec 2026): what M7, M8 and E3 to E7 track as "From E2" TODOs, and the planted-package hole, which E6 tracks. `AllowedManifestOrigins` became `AllowedManifestUrls`, as it holds folders and file URLs too.

Prompt:
```
Do enterprise milestone E2 (policy). First show me schemas/policy.v1.json, the qordia-policy decision API, the precedence rule and the PolicySource port. Wait for my OK. Then build the adapters, manifest trust checks, qordia manifest sign, and the ADMX and mobileconfig generators from the schema. If M6 is done, add module integrity checks; otherwise leave a tracked TODO in docs/BUILD_PLAN.md.
```

## E3: Corporate network and identity (needs M4, about 1.5 to 2 weeks)

**Goal:** the runtime works behind authenticated proxies with TLS inspection, and sign-in passes Entra Conditional Access.

Tasks:
- One HTTP client builder used by every adapter that makes network calls (IdP, state, updater, module fetch, telemetry): system proxy, PAC files, authenticated proxies (NTLM and Kerberos through the OS), custom root CAs from the OS store plus policy `CustomCAs`, and client certificates for mTLS (moved here from Part D).
- Document how WebView2 and WKWebView pick up proxy and certificate settings.
- Entra Conditional Access spike first: test the M4 loopback OIDC flow against a tenant with a device-compliance policy. If it fails, add an `IdpClient` adapter using the Windows Web Account Manager broker (WAM) and the macOS Enterprise SSO extension. Research did not confirm this either way, so the spike decides.
- Windows integrated sign-in (Kerberos) for on-premises IdPs (moved here from Part D).
- Map IdP group claims to Qordia roles (used by E6).
- Offline grace period: a locked but usable session for a policy-set time when the IdP is unreachable.
- **From E2 (tracked TODO):** a pinned module whose `.tgz` is on a registry that needs sign-in, as most corporate ones do: send the registry's token, kept by the `SecretStore`, never written in the manifest. The policy keys `ProxyMode` and `CustomCAs` arrive here.

Acceptance:
- [x] Sign-in and state sync work through an authenticated proxy doing TLS inspection with a private CA (mitmproxy in CI).
- [x] mTLS to the state server works with a certificate from the OS store.
- [ ] Sign-in passes an Entra policy that requires a compliant device (manual test, written up in docs).

Left open when E3's code was done (9 Dec 2026): the Entra run above, which needs a tenant with Intune and a compliant VM (the steps are in `docs/security/auth.md`), deferred until a customer needs Conditional Access, so E3 counts as done without it; macOS, which M9 runs; and what E4, E6, M8 and M9 track as "From E3" TODOs. Changed from the tasks: no `ProxyMode` key, as the runtime follows the computer's proxy settings, which IT already sets; past `OfflineGraceMinutes` the session ends rather than locks, and within it the desk works as usual; Kerberos to an on-premises provider happens in the browser the desk opens (`docs/network.md`); proxy sign-in with Kerberos or NTLM is Windows only. The proxy and mTLS checks passed on Windows with `pnpm test:network`. In CI the proxy checks pass too, and so does the one that trusts the proxy's CA from the computer's store without `CustomCAs`, but the Windows runner's logon cannot hold a key in the user's store, so the checks with a client certificate, and the proxy that signs the Windows user in, run only on a computer where it can, such as a developer's.

Prompt:
```
Do enterprise milestone E3. Start with the Entra Conditional Access spike and report the result before anything else. Then show me the shared HTTP client builder design and wait for my OK. Every adapter that makes network calls must use it; do not add a second one.
```

## E4: Audit, telemetry and diagnostics (needs M4, about 2 to 3 weeks)

**Goal:** IT and security teams can see what Qordia does, feed it into their SIEM and monitoring tools, and collect diagnostics, without data going to us.

Design:
- New domain crate `qordia-audit` (pure): the audit event schema (`schemas/audit-event.v1.json`), event builders and redaction rules. `AuditSink` port with adapters for a rotating JSON-lines file, syslog (RFC 5424), OTLP logs, and HTTP (for Splunk HEC and similar).
- First audit events: `auth.signIn`, `auth.signOut`, `auth.sessionLocked`, `permission.denied`, `app.launched`, `app.closed`, `module.loaded`, `module.rejected`, `manifest.rejected`, `policy.applied`, `bridge.connected`, `bridge.rejected`, `workspace.published`, `update.applied`, `update.rejected`. Each has time, user, machine, app identity and outcome, and never a token or context payload. Later milestones add their events to the same schema.
- Each record carries a hash of the previous one, so edits to a local log are detectable (`qordia audit verify`).
- `Telemetry` port with an OpenTelemetry adapter (OTLP over HTTP). Traces: a span per FDC3 broadcast, intent and open, keyed by the FDC3 `traceId` from E1; app launch timing; IPC latency. Metrics: windows, apps, memory and CPU per webview, queue depths against caps. Off by default; enabled and pointed at an endpoint by policy.
- Crash reporting: minidumps for runtime and webview crashes, kept locally and uploaded only to a policy-set endpoint.
- `qordia diagnostics`: one zip with logs, versions, policy, a redacted manifest and recent audit records.
- Optional fleet heartbeat (policy): runtime version, WebView2 version, OS and update ring.
- **From E12 (tracked TODO):** `@qordia/storage-server` and the Rust state service emit audit events for document writes, deletes and refusals, with the user and the place but never the document.
- **From E2 (tracked TODO):** the policy keys `TelemetryMode`, `TelemetryEndpoint` and `AuditSinks` go in `schemas/policy.v1.json`, so the ADMX and the profile carry them.
- **From E3 (tracked TODO):** the HTTP audit sink, the OTLP exporter, the crash upload and the heartbeat make their requests through `Network` in `qordia-adapter-http` (ADR 0012), so they follow the computer's proxies, `CustomCAs` and client certificates. No second HTTP client.

Acceptance:
- [x] Each audit event type is emitted by a test and appears in the file, syslog and OTLP sinks.
- [x] No token or context payload appears in any audit record or telemetry (test it).
- [x] Editing one line in the audit file is caught by `qordia audit verify`.
- [x] In Jaeger, a broadcast from the blotter to the chart shows as one trace across both apps.
- [x] With telemetry off by policy, nothing is sent to any telemetry endpoint.

Left open when E4 was done (10 Dec 2026): the emitters of `bridge.*` (M7), `workspace.published` (E6) and `update.*` (M9), whose events are in the schema and pass every sink's test already; memory and processor time per webview (E9); the heartbeat's update ring (E7); `qordia diagnostics` in the CLI (M8); and macOS (M9), each tracked there. Changed from the design: a failure's record has the platform's error `code` and a redacted, shortened `reason`. The storage services write unsealed records on stdout, so `qordia audit verify` is for the runtime's files only. They record no reads, and a refusal by the state service's router, before its handlers run (such as a path that is not UTF-8), is not recorded. Telemetry goes out through our own OTLP requests over `Network`, not the OpenTelemetry SDK. An `otlp+https` entry in `AuditSinks` gets audit records with telemetry off, as audit and telemetry are set apart. Crash dumps are sent as a desk next starts, in Crashpad's form, and WebView2 keeps its dumps for the desk rather than sending them to Microsoft; a panic leaves no dump. `--diagnostics` with no stderr says where the zip is in a dialog, which waits. The first check runs as two Rust tests, the file's in `qordia-adapter-audit` and syslog's and OTLP's in `qordia-adapter-http`, plus `pnpm test:audit` with the real runtime; the third, on the run the Rust tests seal, in `@qordia/cli`'s tests, while every tool verifies the runtime's own files.

Prompt:
```
Do enterprise milestone E4. First show me schemas/audit-event.v1.json, the qordia-audit API, the AuditSink and Telemetry ports and the redaction rules. Wait for my OK. Then build the sinks, the OTel adapter, crash reporting and qordia diagnostics. Reuse the M4 redaction layer; do not write a second one.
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
- [x] Save, quit, relaunch and restore reproduces the windows, channels and app state.
- [x] A layout saved on machine A restores on machine B for the same user.
- [x] Two writers on the same layout produce a conflict that resolves per policy, with property tests on the policy.
- [x] Offline edits sync once the server is reachable again, and the offline queue respects its cap.
- [x] Unplugging a monitor never places a window off-screen.
- [x] A `sensitive` key never appears in server requests (test it).
- [x] The client and the server use the same `qordia-workspace` code (jscpd and dependency check prove no copy).

Phase 2 (not in this milestone): admin publishing of team layouts, layout locking, version history and rollback, and an audit trail UI.

Prompt:
```
Do milestone M5 (state and layout management). First show me: the workspace snapshot schema, the StateStore port, the migration design, state-api.yaml and the conflict policy. Wait for my OK. Then build qordia-workspace, then the SQLite adapter, then the HTTP adapter, then the reference server reusing the same domain crate.
```

## E12: Pluggable storage with no Rust (needs M5; about 2 to 3 weeks)

**Goal:** a company can keep layouts, window positions, app state and settings in its own database or its own API, without writing Rust. The desktop never holds database credentials and never connects to a database.

### Where storage stands in the main plan

- M5 defines a workspace snapshot (`schemas/workspace.v1.json`): windows, bounds, monitor id, app instances, channel membership and per-app state, with a `schemaVersion`.
- Snapshots and shared state go through the Rust `StateStore` port. The adapters are SQLite (local, on the user's machine) and HTTP (remote, the `state-api.yaml` contract with ETag concurrency, an offline queue and optional live updates).
- The remote side is a reference server (axum and Postgres) that reuses the Rust `qordia-workspace` crate.
- The gap: a new backend needs either a Rust adapter (which means a custom runtime) or a server that re-implements the Rust conflict and migration rules. There is no TypeScript or Node way to plug in storage, and no ready-made connectors for other databases.

### Design: the desktop only talks HTTPS; databases plug in on the server

```
Desktop runtime (no DB credentials)
  └─ HTTPS + user's SSO access token (from the M4 token broker)
       └─ Storage service (customer-hosted)
            ├─ Option A: @qordia/storage-server + a provider package  → their database
            └─ Option B: their own API implementing the Qordia Storage Protocol
```

1. **The desktop never connects to a database.** The runtime has one remote storage client, the existing HTTP `StateStore` adapter. It authenticates with the signed-in user's access token from the M4 broker, scoped to a `qordia.state` audience. There is no database driver, connection string or secret in the runtime, the manifest or any webview. Database credentials exist only on the server, in its own secret store (environment variables, Key Vault, AWS Secrets Manager, Kubernetes secrets, or a managed identity).
2. **The server is a thin, "dumb" store.** Conflict resolution and schema migrations move to the client side, in `qordia-workspace`, which the runtime already has. The server only needs a compare-and-swap: store a document under a key, return an ETag, and refuse a write whose `If-Match` is stale. That is what makes a storage server easy to write in any language.
3. **Qordia Storage Protocol.** `state-api.yaml` becomes a stable, versioned contract (`/v1`). The required core:
   - `GET /v1/{scope}/{kind}/{key}` returns the document and its ETag
   - `PUT /v1/{scope}/{kind}/{key}` with `If-Match` (or `If-None-Match: *` to create) returns the new ETag, or `412` on a conflict
   - `DELETE` with `If-Match`
   - `GET /v1/{scope}/{kind}?cursor=` lists keys with paging
   - optional `GET /v1/events` (server-sent events) for live updates, advertised in `GET /v1/capabilities`
   - `scope` is `user`, `team` or `machine`; `kind` is `workspace`, `state`, `settings` or `theme`.
   The server works out the user and tenant from the token, never from the URL, so one user cannot read another user's data by changing a path.
4. **Option A: Node storage server plus provider packages (the default).** `@qordia/storage-server` is a ready-made Node service, also published as a Docker image. It does everything except the database: HTTPS, JWT validation against the IdP's JWKS, user and tenant isolation, role checks for `team` scope (E6), size limits from `limits.rs` (shared through the generated schemas), schema validation, ETags, audit events (E4) and live updates. A provider is a small TypeScript interface:
   ```ts
   interface StorageProvider {
     get(ns: Namespace, key: string): Promise<{ value: unknown; etag: string } | null>;
     put(ns: Namespace, key: string, value: unknown, ifMatch: string | null): Promise<{ etag: string } | Conflict>;
     delete(ns: Namespace, key: string, ifMatch: string): Promise<true | Conflict>;
     list(ns: Namespace, cursor?: string): Promise<{ keys: string[]; cursor?: string }>;
     watch?(ns: Namespace, onChange: (key: string) => void): () => void;
   }
   ```
   `Namespace` carries tenant, user (or team) and kind, filled in by the server, so a provider cannot forget isolation.
5. **Ready-made providers (npm packages, config only):** `@qordia/storage-postgres`, `@qordia/storage-sqlserver`, `@qordia/storage-mysql`, `@qordia/storage-mongodb`, `@qordia/storage-s3` (any S3-compatible store) and `@qordia/storage-azure-blob`. Each one creates its own table or collection on first run and uses the database's native compare-and-swap. A company with another database writes its own provider in about 50 to 100 lines of TypeScript, using `@qordia/storage-provider-kit`.
6. **Option B: bring your own API.** A company that already has a service (Java, .NET, Python, anything) implements the Qordia Storage Protocol directly. `npx @qordia/storage-conformance --url <url> --token <test token>` runs the protocol test suite against it, including conflicts, isolation and limits, so they know it works before any desktop points at it.
7. **Routing by kind.** The manifest `state.remote` section can send each kind to a different service, for example layouts to the company's own API and settings to `@qordia/storage-server`. Policy (E2) can lock these URLs so users cannot redirect their data.
8. **Local storage stays local.** The SQLite store remains the local cache and offline queue. A policy option `state.local.mode` can be `cache` (default), `memory` (nothing written to disk, for locked-down machines) or `off`.
9. **Moving data.** `qordia storage export` and `qordia storage import` move documents between services as JSON lines, so a company can start on the reference server and move to its own database later.
10. **The reference Rust server stays** as one more implementation of the same protocol, and passes the same conformance suite. It is no longer the only way to host storage.

### Tasks
- Freeze `state-api.yaml` as the Qordia Storage Protocol `/v1`, with the capabilities endpoint and the token audience.
- Move all conflict and migration decisions to the client in `qordia-workspace`, so the server needs only compare-and-swap. Update the reference server to match.
- Build `@qordia/storage-server` (Node, framework of choice, generated validators from `schemas/`), the `StorageProvider` interface and `@qordia/storage-provider-kit` (test helpers and a reusable contract test suite for providers).
- Build the providers: Postgres, SQL Server, MongoDB and S3 first; MySQL and Azure Blob next. Each passes the provider contract tests against the real database in Docker.
- Build `@qordia/storage-conformance` for Option B APIs.
- Publish a Docker image and a Helm chart for `@qordia/storage-server`, configured by environment variables (`QORDIA_STORAGE_PROVIDER`, `QORDIA_JWKS_URL`, `QORDIA_AUDIENCE`, plus the provider's own settings).
- CLI: `qordia storage serve --provider <package>` (local dev), `qordia storage test <url>`, `qordia storage export` and `import`.
- Docs: "Store layouts in your own database" (Option A), "Implement the storage protocol" (Option B), and a security page on why the desktop never holds database credentials.

### Acceptance
- [x] With `@qordia/storage-sqlserver` behind `@qordia/storage-server`, a layout saved on machine A restores on machine B for the same user, with no Rust installed anywhere in the setup.
- [x] A scan of the runtime, manifest, webview storage and IPC traffic finds no database connection string or credential (test it).
- [x] A request with another user's token cannot read or overwrite this user's documents, whatever the URL says (conformance test).
- [x] Two writers on the same layout get a `412` for the stale write, and the client resolves it by the existing policy.
- [x] Every first-party provider and the reference Rust server pass the same conformance suite.
- [x] A sample Option B server in another language (for example a 100-line Python or .NET example) passes `@qordia/storage-conformance`.
- [x] With `state.local.mode = memory`, nothing is written to disk on the client. Scope: the desk's own copy of the user's layouts and state. What apps store in their pages stays in WebView2's profile, and the refresh token in the OS keyring (docs/manifest.md).

Left open when E12 was done (5 Dec 2026): the CLI's `storage` commands (M8), publishing the image and chart (M9), building the image from the lockfile (E7), role checks for `team` writes, routing by kind and page storage in memory mode (E6), a sync before the desk quits (E9), storage audit events (E4), policy for `state.local.mode`, with `off`, and the remote URLs (E2), and the MySQL and Azure Blob providers (after the pilot), each tracked there.

### Prompt
```
Do enterprise milestone E12 (pluggable storage). The desktop must never hold database credentials or connect to a database; it only calls the storage service over HTTPS with the user's token. First show me: the frozen Storage Protocol v1 (state-api.yaml diff), the change that moves conflict and migration logic fully client-side, the StorageProvider TypeScript interface, and the server's auth and isolation design. Wait for my OK. Then build @qordia/storage-server, the provider kit, the Postgres, SQL Server, MongoDB and S3 providers, and the conformance suite. Reuse the generated schemas and limits; do not hand-copy them into TypeScript.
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
- [x] The dock, notifications and launcher work as modules. Removing one from the manifest removes it cleanly.
- [x] A sample third-party module (`examples/modules/audit-log`) logs every broadcast through an interceptor.
- [x] Each module that is denied a permission gets a clear error.
- [x] No first-party module imports anything that is not public, and jscpd finds no duplication across modules.

Prompt:
```
Do milestone M6. Start with the module manifest schema, the qordia-modules API and the ModuleContext .d.ts, and get my OK. Then build the module host, then each first-party module in this order: intent-resolver, notification-center, dock, launcher, inspector. Use the same public API a third party would.
```

## E5: Theming and customisation (needs M3; module parts need M6; about 2 to 3 weeks)

**Goal:** one theme drives the runtime's own windows, every first-party module and, by choice, every app. Customers brand and customise Qordia with config and npm packages only, with no compile and no forked modules.

### Design

**Theme format**
- Themes use the W3C Design Tokens Community Group format, whose first stable version (2025.10) was published on 28 Oct 2025. Tokens live in `*.tokens.json`. Light, dark and high-contrast are modes, resolved with the DTCG Resolver Module. Using the standard means designers can export tokens from DTCG-compatible tools, and Style Dictionary can build them.
- `schemas/theme.v1.json` wraps the tokens with assets and options: product name, logos, app and tray icons, splash screen, fonts, window chrome style, and sounds for notifications.
- Qordia defines one **token contract**: a fixed, documented set of semantic tokens (for example `color.surface`, `color.text`, `color.accent`, `color.danger`, `space.*`, `radius.*`, `font.*`, `elevation.*`, `motion.*`, `chrome.titleBar.*`). First-party modules use only these. A theme must fill every contract token, and may add its own.

**Ownership**
- New domain crate `qordia-theme` (pure) owns theme resolution: merge order, mode selection, token reference resolution, and validation (missing contract tokens, cycles, WCAG 2.2 AA contrast for text pairs). The runtime needs the theme in Rust at start-up for native chrome, splash and tray before any webview opens, so Rust is the single owner. TypeScript only consumes the resolved theme.
- `ThemeSource` port with adapters for a local path, an installed npm package and a URL (with the E2 integrity rules).

**Precedence** (lowest to highest): built-in default theme, then the theme package named in the manifest, then manifest `theme.overrides`, then user preferences if allowed. Machine policy can lock any of it (`LockedSettings`, E2), for example to force the corporate brand but allow dark mode.

**Following the OS**
- Light and dark, high contrast (`forced-colors`), accent colour and reduced motion follow the OS by default, and change live without reloading apps.

**Delivery to apps**
- The preload injects the resolved tokens as CSS custom properties (`--q-color-surface`, …) on every app webview, and updates them live. It adds no style resets, so apps that ignore the theme look exactly as before. Per app, `theme.inject` can be `vars` (default) or `off`.
- `@qordia/platform`: `theme.get()`, `theme.onChange()`, `theme.setMode()` (if policy allows). `@qordia/react`: `useTheme()`.
- `@qordia/theme` (generated at build, not hand-written): a CSS file of the variables, a Tailwind preset and TS types for the token contract, so apps can use the same tokens with any framework.

**Native window chrome**
- Two chrome styles from the theme: `native` (OS title bar, coloured where the OS allows) or `custom` (frameless window with a themed title bar from `modules/ui-kit`, with the channel colour, title and window buttons). Windows 11 backdrop effects (Mica or Acrylic) through Tauri's window effects where supported, falling back to a solid colour.
- Tray icon, splash screen, about box and OS notification icons come from the theme's assets.

**Themes as packages**
- A theme is an npm package with a `qordia-theme.json` and assets, and **no JavaScript**, so it cannot run code. Example: `@acme/qordia-theme`.
- CLI: `qordia add theme <package>`, `qordia theme new` (starter from the default theme), `qordia theme validate` (schema, contract coverage, contrast) and `qordia theme preview` (opens a gallery of every first-party module and window state in each mode).
- The branded installer from M8 takes its name, icons and splash from the theme package, so branding is set once.

### Customisation (beyond the look)

- **Settings framework.** Every module already declares `contributes.settings` (M6). A new first-party `modules/settings` module renders a settings UI from those schemas: one generic form, no per-module UI code. Settings have scopes (`user`, `team`, `machine`), user settings roam through the state service `user` scope (M5), and policy can lock any setting.
- **First-party module options** (all as settings, no code): dock position (top, left, right, floating), size, auto-hide and which items show; launcher hotkey and search sources; notification position, duration and sound; resolver layout.
- **Keyboard shortcuts.** One shortcut registry with user overrides and conflict detection, shown in the settings UI.
- **Replaceable surfaces.** Beyond the M6 rule that any first-party module can be swapped, add named slots for a custom title bar, sign-in screen, splash and empty-workspace screen. A slot is filled by a web module and falls back to the default.
- **Localisation.** All first-party strings go through one i18n package with locale fallback and right-to-left support. A theme package or a separate locale package can add or override strings.
- **Per-team defaults.** Team-scoped theme, settings and layouts can be published by an admin (uses the admin service from E6 when it exists; until then, a team defaults file referenced from the manifest).
- **From E2 (tracked TODO):** the policy key `LockedSettings` goes in `schemas/policy.v1.json` with what enforces it.

### Acceptance
- [ ] Switching the theme package in the manifest rebrands the dock, launcher, notifications, resolver, title bars, tray icon and splash, with no rebuild.
- [ ] Switching the OS to dark or high contrast updates every first-party module and every app that uses the variables, live, with no reload.
- [ ] An app with `theme.inject: off` renders exactly as before (screenshot test).
- [ ] `qordia theme validate` fails on a missing contract token and on a text pair below WCAG 2.2 AA contrast.
- [ ] A theme package that contains a `.js` file is refused.
- [ ] A setting locked by machine policy shows as locked in the settings UI and cannot be changed through the SDK.
- [ ] The settings UI renders settings for a third-party module with no code in `modules/settings` for it.
- [ ] Theme resolution is property-tested (precedence, no cycles, every contract token present after resolution).

### Prompt
```
Do enterprise milestone E5 (theming and customisation). First show me schemas/theme.v1.json, the token contract, the qordia-theme resolution API and precedence, the ThemeSource port, and the theme and settings .d.ts for @qordia/platform. Wait for my OK. Use the W3C DTCG 2025.10 token format and resolver modules. Generate @qordia/theme outputs from the contract; do not hand-write CSS variables in more than one place. If M6 is not done yet, build only the runtime, SDK and chrome parts, and leave the settings module and slots as a tracked TODO.
```

## E6: Data protection, isolation and RBAC (needs M5, M6 and E2; about 2 weeks)

Tasks:
- **Per-app isolation:** each app gets its own WebView2 user data folder or profile and its own WKWebView data store, unless the manifest groups apps into a shared `session`.
- **Encryption at rest:** the local SQLite store is encrypted with a key held in DPAPI or the Keychain through the `SecretStore` port.
- **Data loss controls:** policy-driven capabilities for screen capture blocking (Windows display affinity, macOS window sharing type), clipboard rules between apps, print and downloads, each as a decision in `qordia-permissions` driven by `qordia-policy`.
- **RBAC:** IdP group claims (E3) map to roles. The app directory, team layouts, modules and team theme are filtered by role on the client and on the state server.
- **Admin service (moved here from Part D):** a small service next to the state server that serves signed manifests, the app directory, team layouts, team settings and theme, and fleet heartbeat data. It reuses `qordia-types`, `qordia-policy` and `qordia-workspace`.
- **State server:** tenant isolation, retention and per-user deletion (GDPR), backups and HA guidance.
- **From E12 (tracked TODO):** with `state.local.mode` `memory`, what pages store stays off the disk too: one InPrivate session shared by every webview of the desk, or a profile removed when it quits, on Windows and macOS.
- **From E12 (tracked TODO):** role checks for writes to `team` scope in `@qordia/storage-server`, the Rust state service and the conformance suite. Until then, team documents are read-only to desks.
- **From E12 (tracked TODO):** routing by kind (E12, design point 7): `state.remote.kinds` sends a kind to another service with its own scopes, such as layouts to the company's own API and state to `@qordia/storage-server`. E2's lock on the `state.remote` URLs covers the URL of each kind too, so that routing cannot redirect a user's data.
- **From E2 (tracked TODO):** `DataProtection.*` policy keys for the capture, clipboard, print and download controls, and `StateLocalMode` `off`, with no local store at all.
- **From E3 (tracked TODO):** roles come from `auth.roles` at sign-in, and a restarted desk takes them from the session in the user's keyring, which any program running as the user can change. So the desk's roles only decide what it shows; role checks on the state server read the verified token, never the desk's word. Work roles out again from the ID token a refresh returns, so a user moved between groups need not sign in again and a restored session's roles are replaced once the provider answers. Decide whether apps see the user's roles.
- **From E2 (tracked TODO):** planted packages. A package is looked for in every `node_modules` folder above a local desk, and one found there wins over the runtime's own copy unless `RequireModuleIntegrity` is set. On a shared computer, another user can plant one in a folder any user may create, such as `C:\ProgramData\node_modules\@qordia\dock`, and every desk below it runs that code. Stop the search at folders the user owns, or let the runtime's own copy of an `@qordia/*` package win.
- **From E4 (tracked TODO):** `workspace.published`, recorded through the `Auditor` when a desk publishes a team layout or workspace. The event is in `schemas/audit-event.v1.json` and `qordia-audit` already. The storage services record the write itself (`storage.written`).

Acceptance:
- [ ] Two apps without a shared `session` cannot read each other's cookies or storage (test it).
- [ ] The local store file is unreadable without the OS-held key.
- [ ] With capture blocking on, a screenshot of a protected window is blank.
- [ ] A user without the role does not see a restricted app in the launcher, and the state server refuses its team layout.

Prompt:
```
Do enterprise milestone E6. First show me the isolation design per OS, the data-protection capabilities in qordia-permissions, the role mapping and the admin service API. Wait for my OK.
```

## E9: Resilience, multi-monitor, VDI and accessibility (needs M6, about 2 weeks)

Tasks:
- **Resilience:** runtime watchdog, automatic reload of a crashed webview with a capped retry budget, hung-app detection, and a cached last-known-good signed manifest for offline start.
- **Multi-monitor and DPI:** tests for per-monitor DPI with mixed scaling, monitor hot-plug, sleep and resume.
- **VDI:** test on Citrix and Azure Virtual Desktop with non-persistent profiles and no GPU; document where the WebView2 user data folder should live.
- **Window management spike:** Tauri multi-webview for docking groups and tabs (Part D), since it is still unstable and trading users expect it.
- **Accessibility:** first-party modules meet WCAG 2.2 AA, work with Narrator, NVDA and VoiceOver, and support high contrast (E5 provides the high-contrast theme mode). Add axe checks to CI. Prepare a VPAT.
- **From E12 (tracked TODO):** the desk syncs once, for a few seconds at most, before it quits or signs out. Without it, the changes since the last sync wait for the next start on that computer, and a desk with `state.local.mode` `memory`, or on a non-persistent profile, loses them.
- **From E4 (tracked TODO):** memory and processor time per webview. E4 measures the runtime's processes and WebView2's as two groups, as WebView2 shares its renderer processes between the desk's webviews and does not say which page each one serves.

Acceptance:
- [ ] Killing a webview process reloads the app within the retry budget.
- [ ] The runtime starts offline from the cached signed manifest.
- [ ] axe reports no serious issues in any first-party module.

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
- **From E2 (tracked TODO):** the policy key `BridgeEnabled`: when 0, the runtime opens no bridge.
- **From E4 (tracked TODO):** the bridge records `bridge.connected` and `bridge.rejected` through the desk's `Auditor`. Both are in `schemas/audit-event.v1.json` and `qordia-audit` already, with the app or extension they name; a rejection gives its `code` and never the token it was offered.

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
- **From E12 (tracked TODO):** `qordia storage serve --provider <package>` (local dev, over `@qordia/storage-server`), `qordia storage test <url>` (over `@qordia/storage-conformance`), and `qordia storage export` and `import`, which move documents between services as JSON lines.
- **From E3 (tracked TODO):** the CLI's downloads (the runtime packages, the release URL and `QORDIA_RUNTIME_MIRROR`) work behind a proxy that wants a password and inspects TLS. Node.js uses the computer's CAs and the `HTTPS_PROXY` variables only when asked, with `NODE_USE_SYSTEM_CA=1` (from 22.19) and `NODE_USE_ENV_PROXY=1` (from 22.21), and the repo asks only for Node.js 22. So the CLI either needs those versions or handles both itself, and `qordia doctor` says which proxy and CAs it uses.
- **From E2 (tracked TODO):** `qordia validate --policy <file>` checks a policy file against `schemas/policy.v1.json` and says what each setting would refuse. `qordia manifest keygen` and `sign` (E2) move into the command structure.
- **From E4 (tracked TODO):** `qordia diagnostics [--manifest <path or URL>] [<file>]`, which runs the cached runtime with `--diagnostics`, its stderr piped, and prints where the zip is. A release build on Windows is no console program, so without it a script must redirect stderr itself (`docs/telemetry.md`).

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
  - **From E12 (tracked TODO):** push the `@qordia/storage-server` image to a registry and its Helm chart as an OCI artifact, then give the chart's `image.repository` that default
- Shared runtime installer: a per-user and a machine-wide MSI on Windows and a PKG on macOS. It installs the launcher, registers `qordia://`, and supports Fixed Version WebView2 and admin config (registry or config file path).
- Side-by-side runtimes: the launcher keeps several runtime versions and starts the one a manifest pins, with a fallback rule and a cleanup policy.
- Updates: the runtime self-updates via the Tauri updater plugin (stable and beta channels, per-deployment pin, rollback). Desks update by changing the manifest and app bundles on the server, with no reinstall.
- Logging to a rotating file, with a redacted "collect diagnostics" command. Done in E4: the log files, the tray's **Collect diagnostics** and `--diagnostics` (`docs/telemetry.md`).
- **From E4 (tracked TODO):** `update.applied` and `update.rejected`, recorded through the `Auditor` when the runtime updates itself or refuses an update. Both are in `schemas/audit-event.v1.json` and `qordia-audit` already.
- **From E4 (tracked TODO):** macOS, which E4 wrote for but never built or ran: the log, audit and crash folders, the Crashpad monitor and its dumps, `--diagnostics`, and `pnpm test:audit`, `test:telemetry`, `test:crashes` and `test:diagnostics`. WKWebView's crashes are not gathered: WebView2's crash folder is Windows only.
- **From E3 (tracked TODO):** the updater's requests go through `Network`, so updates follow the computer's proxies, `CustomCAs` and client certificates. Check whether the Tauri updater plugin can make its requests through `Network`'s client; if not, fetch the update through `Network` and hand the plugin the bytes.
- **From E3 (tracked TODO):** macOS, which E3 wrote for but never built or ran: the proxies in System Settings, `CustomCAs` beside the system's trust, a proxy that wants a password, a registry token kept with `security add-generic-password` (and whether macOS asks the user before the desk reads it), and how WKWebView pages follow proxies and CAs. Signing in to a proxy as the user (Kerberos) and client certificates from the Keychain are Windows only for now.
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

## E7: Updates, supply chain and WebView2 governance (needs M9; CI parts can start now; about 1.5 weeks)

Tasks:
- **Updater:** pin `tauri-plugin-updater` 2.12.0 or later and enable `requireSignedVersion`, which fixes the downgrade attack in CVE-2026-95625. Sign every release with the current Tauri CLI.
- **Signing key:** held in an HSM or cloud KMS, with a rotation and revocation plan; each release ships the next public key.
- **Update modes from policy:** `self`, `managed` (IT deploys MSI, MSIX or PKG through Intune, SCCM or Jamf; self-update off) and `off`. Internal mirror via `UpdateMirrorUrl`. `pilot` and `broad` rings beside stable and beta. Machine-wide installs default to `managed`.
- **Supply chain (can start now):** SLSA build provenance with Sigstore attestations for every binary and npm package, a signed CycloneDX SBOM per artifact, npm trusted publishing instead of tokens, `cargo-vet`, `cargo-audit` and `npm audit` gates, and grouped Dependabot or Renovate updates. `qordia verify <file>` checks signature, provenance and SBOM.
- **WebView2:** default to Evergreen as Microsoft recommends, keep Fixed Version as an option and document that the customer must then patch it. Check a minimum WebView2 version at start-up with a clear error. A weekly CI job runs smoke and conformance tests against WebView2 Beta and Dev. Document the `UpdatesSuppressed` window and the `DowngradeVersion` policy (generally available since June 2026, rolls one app back to N-1 or N-2).
- **Platform matrix:** publish supported Windows and macOS versions and the WebView2 minimum.
- **From E12 (tracked TODO):** build the `@qordia/storage-server` image from `pnpm-lock.yaml`, not from what npm resolves when it is built, and run the conformance suite against the image itself in CI.
- **Group Policy and MDM files:** ship the E2 ADMX/ADML and `.mobileconfig` with the installers, with Intune, SCCM, GPO and Jamf guides.
- **From E2 (tracked TODO):** the policy keys `UpdateMode`, `UpdateChannel` and `UpdateMirrorUrl`.
- **From E4 (tracked TODO):** the heartbeat names the update ring, once `UpdateChannel` exists. It names the runtime's and WebView2's versions and the operating system now.

Acceptance:
- [ ] A crafted update manifest pointing at an older signed release is refused.
- [ ] With `UpdateMode=managed`, the runtime never contacts the update endpoint.
- [ ] Every release artifact has a provenance attestation that `gh attestation verify` accepts.
- [ ] A machine below the WebView2 minimum shows the clear error.

Prompt:
```
Do enterprise milestone E7. List the keys, secrets and accounts it needs and where I must add them; never generate or commit real ones. Then show me the update modes, the key rotation plan and the CI supply-chain steps, and wait for my OK.
```

## After the pilot

- **From E12 (tracked TODO):** `@qordia/storage-mysql` and `@qordia/storage-azure-blob`, when a customer needs one. Each passes `checkProvider` against the real database in Docker, and the conformance suite behind `@qordia/storage-server`. Until then, a company with either writes its own provider or its own service.

## E11: Coexistence, .NET client and procurement pack (needs E1 and M7; about 2 weeks)

Tasks:
- **Agent Bridging 3.0 (experimental flag):** connect Qordia to an existing Here or io.Connect desk, so customers can move one desk at a time.
- **Migration shims** (Part D): keep as planned, after bridging.
- **.NET client** (moved here from Part D), generated from the vendored DACP schemas. Java waits for the FDC3 3.1 Java binding.
- **Procurement pack:** security whitepaper, data-flow diagrams, SIG Lite and CAIQ answers, VPAT (from E9), the support policy (E8) and the pen-test summary. SOC 2 Type II only if Qordia offers a hosted service.
- **Licence:** Apache-2.0 for its patent grant, and DCO sign-off for contributors (if not already decided in M0).

## E10: Optional FDC3 2.x compatibility package (only if a customer needs it; about 1 week)

Run this only if a pilot customer brings FDC3 2.x apps that call functions removed in 3.0 and cannot change them. Otherwise skip it.

Tasks:
- `@qordia/fdc3-compat-2`: an `api/v2.ts` shape over the `core/` that E1 split out. It adds a per-app `fdc3.api` manifest field. It adds back the functions 3.0 removed as thin mappings onto 3.0 calls, and passes 2.x-shaped metadata to old handlers. No second agent and no logic beyond the mapping.
- The SDK picks it per app when the manifest sets `fdc3.api: "2.2"` or the app's AppD `fdc3Version` range excludes 3.0. The compat package is only loaded for those apps.
- Add the FINOS 2.2 conformance runner to CI, run against the facade.

Acceptance:
- [ ] FDC3 2.2 conformance passes against the facade, with no second agent in the dependency tree.
- [ ] Apps without the setting still get the pure 3.0 API.

Prompt:
```
Do enterprise milestone E10 (optional FDC3 2.x compatibility package). First list every function FDC3 3.0 removed and how @qordia/fdc3-compat-2 maps each onto a 3.0 call, and show how the SDK selects it per app. Wait for my OK. Do not change qordia-fdc3 or add a second agent.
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
- *Note (3 Dec 2026):* some of these now have E milestones. Kerberos and client certificates are in E3, the remote app directory and config server in E6, the window management spike in E9, and the .NET client and agent bridging in E11.

# Tips for running this with Claude Code

- Keep each session to one milestone. Run `/clear` between milestones; CLAUDE.md, the standards and this plan carry the context.
- Ask for the design (ports, schema, .d.ts or ADR) first, and approve it before any code. This catches most wrong turns cheaply.
- After each milestone, ask: "Run all acceptance checks and `cargo xtask check` for M<n>, report pass or fail with evidence, and update docs/BUILD_PLAN.md checkboxes."
- Use `/code-review` and `/simplify` before merging each milestone branch. `/simplify` is good at spotting duplication and over-abstraction.
- Things Claude Code cannot do for you: signing certificates, Apple and Microsoft accounts, a real identity provider tenant, and testing on physical multi-monitor setups.

---

# Sources for the enterprise milestones

- FDC3 v3.0 release notes: https://github.com/finos/FDC3/releases/tag/v3.0
- FINOS blog, "FDC3 3.0: Secure by Design, Ready for AI, and Easier to Build On" (24 Jun 2026): https://www.finos.org/blog/fdc3-3.0-secure-by-design-ready-for-ai-and-easier-to-build-on
- FDC3 Standard WG meeting, 22 Oct 2026: https://github.com/finos/FDC3/issues/2298
- W3C Design Tokens Community Group, first stable version (28 Oct 2025): https://w3.org/community/design-tokens/2025/10/28/design-tokens-specification-reaches-first-stable-version/
- Design Tokens Format Module 2025.10: https://www.w3.org/community/reports/design-tokens/CG-FINAL-format-20251028/
- Design Tokens Resolver Module 2025.10: https://www.w3.org/community/reports/design-tokens/CG-FINAL-resolver-20251028/
- Tauri security, application lifecycle: https://v2.tauri.app/security/lifecycle/
- CVE-2026-95625 (Tauri updater downgrade): https://www.sentinelone.com/vulnerability-database/cve-2026-95625/
- WebView2 enterprise management: https://learn.microsoft.com/microsoft-edge/webview2/concepts/enterprise
- WebView2 Downgrade Version policy (RM561329): https://mc.merill.net/message/RM561329
- CSA note on EU CRA reporting: https://labs.cloudsecurityalliance.org/research/csa-research-note-eu-cra-reporting-deadline-20260903-csa-sty/
- io.Connect Desktop 10.4 changelog: https://docs.interop.io/desktop/getting-started/changelog/platform/10-4/index.md
