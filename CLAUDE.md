# Qordia

An open-source desktop interop platform built on Tauri 2. It runs many web apps in native windows. It shares context and intents between them through FDC3 3.0. Developers extend it with modules written in TypeScript, Rust, or any language via a local bridge.

## Product principles
- Developer experience comes first. A web developer gets two linked apps running within 5 minutes of `npx create-qordia`.
- Follow standards before adding our own APIs. `window.fdc3` is pure FDC3 3.0. FDC3 3.0 apps, and FDC3 2.x apps that use no APIs removed in 3.0, run unchanged. There is no 2.2 agent or facade unless milestone E10 is done. Our extras live in `@qordia/platform`.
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
- Rust follows NASA/JPL "Power of 10" rules, adapted for Rust. That means simple control flow and no recursion, every loop and queue bounded, functions of 60 lines or fewer, invariants asserted, and no unwrap, expect or panic outside tests. It also means no unsafe code outside the `qordia-sys-*` crates (ADR 0010), and zero warnings.
- Architecture is hexagonal (ports and adapters). Domain crates are pure Rust with no Tauri, no I/O and no async runtime. Adapters implement ports. The shell is only a composition root.
- One source of truth for everything: JSON Schemas generate the types, and one crate owns each concept. Duplicate code blocks fail CI.
- `cargo xtask check` must pass before every commit.

## Architecture (do not change without an ADR in docs/adr/)

Dependency direction is strictly inward: `shell -> adapters -> runtime -> domain -> core`. Inner crates never import outer ones, and CI checks this. Beside the core sits the `sys` layer, the `qordia-sys-*` crates: only adapters may depend on them, and they depend on no crate of ours (ADR 0010).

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
  - `qordia-modules`: module manifests (`qordia-module.json`), the module registry, contribution resolution, interceptor chain
  - `qordia-policy`: machine policy (`schemas/policy.v1.json`): the levels and their precedence, the decisions they make (which desks open, signed desks, which modules run, what a desk keeps on disk, which CAs and client certificates the runtime trusts and presents, how long a desk works offline), with a `PolicySource` port
  - `qordia-audit`: audit records (`schemas/audit-event.v1.json`): the events and what a record says of each, the hash chain that seals them, holding back repeats, and what records, telemetry and diagnostics may show, with `AuditSink` and `Telemetry` ports
- `qordia-runtime`: the application layer. It holds use cases (launch app, save workspace, sign in) and the internal event bus. It depends only on domain crates and their ports.
- Adapters. Each implements ports and holds no business rules:
  - `qordia-adapter-tauri`: `WindowHost` and `Transport` over Tauri IPC
  - `qordia-adapter-sqlite`: `StateStore`
  - `qordia-adapter-http`: remote `StateStore` and `IdpClient`, and `Network`, which makes every HTTP client of the runtime so each follows the computer's certificates and proxies (ADR 0012); `AuditSink` to syslog, OTLP, Splunk and HTTP, `Telemetry` and metrics over OTLP, and the crash upload
  - `qordia-adapter-postgres`: `StateStore` for the state service
  - `qordia-adapter-keyring`: `SecretStore`
  - `qordia-adapter-policy`: `PolicySource` from the Windows registry, macOS managed preferences and `/etc/qordia/policy.json`
  - `qordia-adapter-audit`: `AuditSink` to the rotating audit files, the runtime's log files, who and where a desk's records come from, what its processes use, its crash dumps, and the diagnostics zip
  - `qordia-adapter-bridge`: `Transport` over a local authenticated WebSocket (FDC3 Desktop Agent Communication Protocol), used by `@qordia/node` and out-of-process extensions
- `qordia-sys-*`: system calls that no safe crate wraps, and nothing else, behind a safe API. These are the only crates where `unsafe` code may appear: each call allows it per function and documents each block with `// SAFETY:` (ADR 0010).
  - `qordia-sys-windows`: app bars over `SHAppBarMessage`, so the dock can keep an edge of the screen; the proxies WinHTTP names for a URL; and signing in to a proxy as the logged-on user through SSPI
- `qordia-plugin-*`: thin Tauri plugins for features built into the official runtime (snapping, hotkeys, tray). Third parties do not need these; see "extension tiers" below.
- `xtask`: repo automation (`cargo xtask check`, codegen, dependency-direction check, release artifacts).

Apps and services:
- `apps/shell`: the Tauri 2 app, shipped as the signed prebuilt **Qordia runtime**. It is a composition root only: it builds adapters, injects them into the runtime and registers commands. It holds no logic and no customer-specific configuration. It reads the manifest at start-up (`--manifest <path|url>` or `qordia://launch?manifest=<url>`).
- `apps/launcher`: a tiny launcher that installs and selects side-by-side runtime versions, so each desk can pin `runtime.version` in its manifest.
- `services/state-server`: the reference central state service (axum plus Postgres). It reuses `qordia-types`, `qordia-workspace` and `qordia-audit`, and leaves conflicts to the desk (ADR 0007). It is one implementation of the Storage Protocol v1 (ADR 0008).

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
- `storage-server`: `@qordia/storage-server`, the Node storage service (Storage Protocol v1, ADR 0008), also built as a Docker image with a Helm chart. It checks tokens and limits and keeps users apart by the token; a provider package holds the documents. The desk never holds database credentials.
- `storage-provider-kit`: the `StorageProvider` interface, `MemoryProvider`, the provider contract tests (`checkProvider`) and scan helpers.
- `storage-postgres`, `storage-sqlserver`, `storage-mongodb`, `storage-s3`: the first-party providers, configured by environment variables.
- `storage-conformance`: the protocol test suite and its CLI, for any storage service in any language. Every first-party service passes it.

Extension tiers (no tier requires recompiling the runtime):
1. Web modules: npm packages with a module manifest and a JS bundle, loaded at run time.
2. Out-of-process extensions: a prebuilt binary in any language, shipped in an npm package (with per-platform optional dependencies) and connected over the bridge.
3. In-process Tauri plugins: only for core contributors or companies building a custom runtime (documented, not the default path).

Other:
- `modules/*`: first-party web modules (dock, notification-center, launcher, intent-resolver, inspector). They use only public packages.
- `policy/`: the Group Policy templates (ADMX and ADML), the macOS profile and the sample `policy.json`, generated from `schemas/policy.v1.json` by `cargo xtask codegen`.
- `schemas/`: JSON Schemas for the manifest, module manifest, workspace snapshot and IPC messages. These are the single source of truth. FDC3 message schemas are vendored from `@finos/fdc3-schema` 3.0 into `schemas/ipc/fdc3/` and never hand-written; Qordia's own messages live in `schemas/ipc/qordia/`.
- `examples/*`: sample apps (blotter, chart, news) used by the tests and templates, and `storage-python`, a storage service in Python that passes `@qordia/storage-conformance`.

## Tech choices
- Rust stable, edition 2021 or newer, Tauri 2.x (pinned in Cargo.lock), serde, thiserror, tracing. tokio is used in adapters and the runtime only, never in domain crates.
- Codegen: `typify` (or `schemars` round-trip) for Rust, `json-schema-to-typescript` for TS.
- Auth: our own OpenID Connect client rules in `qordia-auth`, `jsonwebtoken`, `keyring-core`, and `tauri-plugin-deep-link` (ADR 0005).
- Official Tauri plugins: single-instance, window-state, updater, notification, deep-link, global-shortcut.
- TypeScript 5 strict, pnpm workspaces, tsup, Vite, Vitest, `@finos/fdc3` and `@finos/fdc3-schema` 3.0.x (pinned) for types and schemas. Node.js 22 or later for every package and the CLI.
- Quality tools: clippy (pedantic plus selected restriction lints), rustfmt, cargo-deny, cargo-machete, cargo-llvm-cov, cargo-fuzz, proptest, miri (core and domain crates), eslint (strict-type-checked), prettier, jscpd. Releases use Changesets.

## Commands
- `pnpm i && pnpm build`: build all packages
- `pnpm dev`: run the shell with the example apps and hot reload
- `cargo xtask check`: run every quality gate (fmt, clippy, deny, machete, deps-direction, jscpd, tests, coverage thresholds)
- `cargo xtask codegen`: regenerate Rust and TS types from `schemas/`
- `pnpm test`: run Vitest; `cargo test --workspace` runs the Rust tests
- `pnpm conformance`: run the FDC3 3.0 conformance suite against the shell (and over the bridge once M7 is done)

## Working rules
- Work milestone by milestone from docs/BUILD_PLAN.md, in the execution order at the top of its Part C. It mixes the original milestones (M0 to M9) and the enterprise milestones (E1 to E12). Finish each one's acceptance checks and quality gates before moving on.
- Design first: show the ports (traits), schemas or .d.ts for approval before implementing.
- Protect the zero-compile path: any feature an app developer uses must work with the prebuilt runtime and Node.js only. If a design needs a runtime rebuild for app developers, stop and write an ADR.
- Before writing new code, search for an existing crate, port or helper that already does it. Extend it, never copy it.
- Write tests with every feature. Unit-test domain crates with fake adapters, and add property tests for anything with invariants.
- Review every step before committing it. Check the change for unused code, correctness, AI slop (filler comments, docs that restate the code, redundant config) and over-engineering (abstractions, options or APIs nothing uses yet). Use `/code-review` and `/simplify`, fix what holds up, and rerun the gates.
- Public API changes need an update to `docs/` and a changeset.
- Never commit secrets, tokens, certificates or real tenant IDs. Use `.env.example`.
- Do not use OpenFin, Here, io.Connect or Finsemble names or copy their APIs verbatim.
- Prefer small PR-sized commits with clear messages.

## Enterprise milestones
- Run an E milestone only when the milestones listed under "Needs" in its heading are done.
- Before designing an M milestone, check whether an E milestone plans the same area differently, and say so in the design step.
- Once an E milestone is done, its acceptance checks stay part of the definition of done for every later milestone.
- Machine policy beats the manifest once E2 is done. Any new setting is checked against policy before use.
- E milestones add new crates (`qordia-policy`, `qordia-audit`, `qordia-theme`) and packages. Add each one to the Architecture section above when its milestone is done.

## FDC3 3.0 in later milestones
- All FDC3 wire mapping goes through the one shared codec, for every transport.
- M5: workspace snapshots store channel contexts with their FDC3 `ContextMetadata`, and restore respects cleared contexts.
- M6: the intent-resolver module follows the FDC3 3.0 `newInstance` and intent listener conflict rules. Notification actions raise intents with metadata.
- M7: the bridge speaks FDC3 3.0 DACP through the shared codec, the FDC3 3.0 conformance suite also runs over the bridge, and `@qordia/node` exposes the FDC3 3.0 API.
- M8: templates and generated sample apps use only FDC3 3.0 APIs.
