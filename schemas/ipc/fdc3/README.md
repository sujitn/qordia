# FDC3 3.0 message schemas

These files are copied verbatim from the published FINOS packages, version 3.0.0:

- `api/`: from `@finos/fdc3-schema`, `dist/schemas/api/`. The Desktop Agent
  Communication Protocol (DACP) messages, their bases and the shared definitions. Not the
  Web Connection Protocol (`WCP*`) or the `fdc3UserInterface*` messages, which connect a
  browser app to a desktop agent and its iframe UIs, and which Qordia does not use.
- `context/context.schema.json`: from `@finos/fdc3-context`, `dist/schemas/context/`. The
  messages refer to it; the generated types treat a context as any JSON value.

They are © FINOS (the Fintech Open Source Foundation) and licensed under the Apache License,
Version 2.0 (see `LICENSE-APACHE` at the repository root).

Do not edit them. `cargo xtask check codegen` fails when a copy differs from its line in
`SHA256SUMS`, or from the published file, which `pnpm install` puts under
`packages/sdk-fdc3/node_modules/@finos/`. To upgrade, bump every `@finos/*` package together, copy
the new files, run `sha256sum --text api/* context/* > SHA256SUMS` in this folder, then
`cargo xtask codegen`.

`cargo xtask codegen` bundles them into one schema (`crates/xtask/src/dacp.rs`) and generates
`qordia_types::fdc3`. TypeScript uses the types `@finos/fdc3-schema` generates from the same
files. See docs/adr/0003-fdc3-agent-and-wire-protocol.md and docs/adr/0006-fdc3-3.md.
