# 0001: Architecture, crate layout and the Power of 10

- Status: accepted
- Date: 2026-12-02
- Milestone: M0
- Changed by: ADR 0010, which adds the `Sys` layer of `qordia-sys-*` crates, the only ones with
  `unsafe` code

## Context

Qordia runs many web apps in native windows and connects them through FDC3 2.2. It has to stay
small at its kernel, safe by default, and easy to review as it grows to many crates and
packages. We want the rules that keep it that way checked by tools, not remembered by people.

## Decision

### Hexagonal architecture in six layers

Dependencies point strictly inward. `cargo xtask check deps` enforces this table, which lives in
`crates/xtask/src/layers.rs`. Changing it needs a new ADR.

| Layer | Crates | May depend on |
|---|---|---|
| L0 types | `qordia-types` (generated from `schemas/`) | external crates only |
| L1 core | `qordia-core` | L0 |
| L2 domain | `qordia-fdc3`, `-windows`, `-permissions`, `-auth`, `-workspace`, `-modules` | L0, L1, other domain crates (Cargo rejects cycles) |
| L3 runtime | `qordia-runtime` | L0 to L2 |
| L4 adapters | `qordia-adapter-*`, `qordia-plugin-*` | L0 to L3 and sys, never each other |
| L5 roots | `qordia-shell` (`apps/shell`), `qordia-state-server` (`services/state-server`) | L0 to L4, never each other |
| sys | `qordia-sys-*` (ADR 0010) | external crates only; only adapters depend on it |
| tooling | `xtask` | no workspace crate; nothing depends on it |

- `qordia-types` sits below `qordia-core`, because the core error model uses the generated
  `ErrorCode`. That keeps a single source of truth for public error codes.
- Banned external crates are checked across each crate's full normal dependency tree (from
  `cargo metadata`), not only its direct dependencies:
  - L0 to L2 may not reach Tauri (`tauri`, `tauri-*`, `tao`, `wry`), an async runtime (`tokio`,
    `async-std`, `smol`, `mio`) or concrete I/O (`reqwest`, `hyper`, `axum`, `rusqlite`, `sqlx`,
    `keyring`, `openidconnect`).
  - L3 may use `tokio` but nothing else on that list.
  - `qordia-state-server` may not reach Tauri.
- The `src/` of pure crates (L0 to L2) also may not name `std::fs`, `std::net`, `std::process`,
  `std::thread`, `std::env`, `std::time::SystemTime` or `std::time::Instant`. xtask parses each
  file with `syn`, so grouped imports (`use std::{fs, env}`), aliases and globs count.
  `#[cfg(test)]` code and `tests/` are exempt, and paths inside macro invocations are not
  inspected. Pure code reaches time and ids through the `Clock` and `IdGen` ports. Real
  implementations live in outer layers, and fakes in `qordia_core::fakes` (feature `fakes`).
- In TypeScript, only `@qordia/protocol` (and the shell package) may depend on `@tauri-apps/*`.
  This is checked in `package.json` by xtask and in imports by eslint.

### Typed ids without macros

`qordia_core::Id<K: IdKind>` is one generic, validated newtype. A crate declares
`pub enum App {} impl IdKind for App { const NAME = "app"; } pub type AppId = Id<App>;`. This
needs no `macro_rules!`, so rule 8 (limit the preprocessor) is untouched. Ids are visible ASCII
only, so two ids that look the same are the same: no zero-width, bidi or look-alike characters.

### Power of 10, adapted

`docs/ENGINEERING_STANDARDS.md` section 1 is adopted as written: the workspace lints in the root
`Cargo.toml` and the thresholds in `clippy.toml`. `cargo xtask check` runs every gate:

| Step | Tool | Enforces |
|---|---|---|
| fmt | rustfmt | formatting |
| hygiene | xtask | `[lints] workspace = true` and `#![forbid(unsafe_code)]` in every crate but the `qordia-sys-*` ones (ADR 0010); files of 400 lines or fewer; no I/O or system clock in pure crates |
| deps | xtask over `cargo metadata` | the layer table and banned crates above, plus the TypeScript Tauri rule |
| codegen | xtask (typify, json-schema-to-typescript) | generated types match `schemas/` |
| clippy | clippy, `-D warnings` | pedantic plus the restriction lints: no `unwrap`, `expect`, `panic`, indexing, or functions over 60 lines; `disallowed-methods` bans unbounded channel constructors (resolved paths, so aliases cannot hide them) |
| machete | cargo-machete | no unused dependencies |
| deny | cargo-deny | advisories, licences, sources |
| jscpd | jscpd | no clone of 60 tokens or more in Rust or TypeScript |
| test | cargo-llvm-cov | all tests pass; core and domain crates have 90% or more line coverage |

### Deviations from the letter of the standards, and why

1. **Test allowances.** Rule 7 bans `unwrap`, `expect`, `panic` and indexing *outside tests*.
   To express "outside tests", `clippy.toml` sets
   `allow-{unwrap,expect,panic,indexing-slicing}-in-tests = true`.
2. **Duplicate crate versions warn.** Tauri's tree pulls more than one version of several
   crates, such as `windows-sys`, `syn` and `getrandom`. `deny.toml` sets
   `multiple-versions = "warn"`, so these are reported but do not fail. Advisories, licences and
   sources still fail. cargo-deny checks Windows and macOS targets only, until Linux is
   supported.
3. **jscpd thresholds.** jscpd only reports a clone that meets both `minTokens` and `minLines`.
   We set 60 tokens and 1 line, so every clone of 60 tokens or more fails. A second pass for
   "8 lines or more" with fewer tokens flags only boilerplate (`mod tests { use super::*; ... }`),
   so it is not run. A long clone of very short lines is left to review.
4. **TypeScript recursion rule.** ESLint's `no-restricted-syntax` cannot compare a call with the
   name of the function it sits in, so it cannot ban recursion. A local rule,
   `qordia/no-recursion` (`tools/eslint-rules/`), catches direct recursion instead. Recursion
   through a second function is left to review.
5. **Generated code.** `crates/qordia-types/src/generated/mod.rs` allows `missing_docs` and
   `clippy::pedantic` for typify's output only. Generated files are also excluded from jscpd,
   prettier, eslint and the file-length check.
6. **Coverage of stubs.** A crate with no instrumented lines, such as an M0 stub, reports "n/a"
   and passes. The 90% floor applies as soon as it has code.

### Deferred gates

These gates arrive with the code they check:
- **miri** on core and domain crates: in M1, when domain crates have logic.
- **cargo-fuzz** on every parser: with the first parser, the manifest in M1.
- **`cargo hack --each-feature`**: when a crate has more than one feature. Today only
  `qordia-core/fakes` exists.

## Consequences

- An architecture violation fails `cargo xtask check` locally and in CI, on Windows and macOS.
- Adding a crate means adding it to the layer table, which forces the architecture
  conversation.
- Adding a schema means running `cargo xtask codegen` and committing both outputs. CI fails on
  stale types.
- The CI build uses `tauri build --debug --no-bundle`. Installers are added with packaging in M7
  and M8.
