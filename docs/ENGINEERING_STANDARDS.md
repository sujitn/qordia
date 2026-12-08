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
| 9 | Restrict pointer use | `#![forbid(unsafe_code)]` in every crate except the `qordia-sys-*` crates (ADR 0010). Those make system calls no safe crate wraps, and nothing else: they deny `unsafe` code, allow it per function, document each block with `// SAFETY:`, and offer a safe API that only adapters use. Review keeps them to that. No `Rc<RefCell<_>>` graphs; prefer owned data and message passing. Trait objects only at port boundaries. | `forbid(unsafe_code)`, `xtask` hygiene and deps, clippy `undocumented_unsafe_blocks`, review |
| 10 | Compile with all warnings; use static analysis | Zero warnings (`-D warnings`). clippy pedantic plus the restriction lints above. cargo-deny (advisories, licences, bans, duplicate versions). cargo-machete (unused deps). miri on core and domain crates. cargo-fuzz on every parser (manifest, IPC messages, workspace snapshots). | CI, `cargo xtask check` |

Workspace lint configuration (root `Cargo.toml`):

```toml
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
undocumented_unsafe_blocks = "deny"

```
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
