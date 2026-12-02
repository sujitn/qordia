# Schemas

JSON Schemas here are the single source of truth for every type that crosses a boundary (IPC,
manifest, storage, HTTP).

- `cargo xtask codegen` generates Rust types into `crates/qordia-types/src/generated/` (typify) and
  TypeScript types into `packages/protocol/src/generated/` (json-schema-to-typescript).
- Commit the generated files. `cargo xtask check codegen` fails in CI when they are stale.
- Write draft-07 schemas with a `title` on the root and on every entry in `definitions`, and a
  `description` on every property. Set `additionalProperties` explicitly.
- A schema may not `$ref` another schema yet: each one is generated on its own, so a shared
  definition would be emitted twice. Codegen gains shared definitions with the first schema
  that needs one (the IPC schemas in M2).
- Version in the file name (`error.v1.json`). A breaking change is a new file, plus a migration
  where data is stored.

| Schema | Generates | Since |
|---|---|---|
| `error.v1.json` | `PlatformError`, `ErrorCode`: the one public error model | M0 |
