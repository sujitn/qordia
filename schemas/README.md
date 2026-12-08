# Schemas

JSON Schemas here are the single source of truth for every type that crosses a boundary (IPC,
manifest, storage, HTTP).

- `cargo xtask codegen` generates Rust types into `crates/qordia-types/src/generated/` (typify) and
  TypeScript types into `packages/protocol/src/generated/` (json-schema-to-typescript).
- Commit the generated files. `cargo xtask check codegen` fails in CI when they are stale.
- Write draft-07 schemas with a `title` on the root and on every entry in `definitions`, and a
  `description` on every property. Set `additionalProperties` explicitly.
- A schema of ours may `$ref` a definition in another, such as
  `platform-manifest.v1.json#/definitions/LocalMode`: codegen uses the other schema's type, in Rust
  and TypeScript, and does not emit a copy. The FDC3 schemas in `ipc/fdc3/` are bundled into one
  instead (see `ipc/fdc3/README.md`).
- A `title` is a type name. Keywords beside a `$ref`, such as a `description`, are kept: the field
  gets the description and the type keeps its name.
- Avoid `pattern`, `default`, `minimum`/`maximum` and `uniqueItems`. typify turns `pattern` and
  `default` into code with a global lazy regex or an `unwrap`, and does not enforce number ranges
  or uniqueness. Check those rules in the crate that owns the concept, with a fix in the message.
- Version in the file name (`error.v1.json`). A breaking change is a new file, plus a migration
  where data is stored.

| Schema | Generates | Since |
|---|---|---|
| `error.v1.json` | `PlatformError`, `ErrorCode`: the one public error model | M0 |
| `platform-manifest.v1.json` | `PlatformManifest`: a desk's branding, apps (FDC3 AppD v2 records plus `window`, `permissions`, `auth`), workspaces, modules, sign-in and state service | M1 |
| `ipc/qordia/windows.v1.json` | `WindowEvent`, `WindowInfo`: app windows and what happens to them | M3 |
| `ipc/qordia/session.v1.json` | `SessionEvent`: the user's session and when it changes | M4 |
| `ipc/qordia/user.v1.json` | `User`: the signed-in user | M4 |
| `ipc/qordia/state-event.v1.json` | `StateEvent`: the value of a state key changed | M5 |
| `ipc/qordia/workspace-event.v1.json` | `WorkspaceEvent`: the desk is being saved | M5 |
| `ipc/qordia/workspace-info.v1.json` | `WorkspaceInfo`: a saved workspace | M5 |
| `workspace.v1.json` | `WorkspaceSnapshot`: a saved workspace | M5 |
| `state.v1.json` | `StateDocument`: a saved document, and what the state service answers | M5 |
| `state-api.yaml` | Nothing: the OpenAPI description of the state service's protocol | M5 |
| `policy.v1.json` | `Policy`: the machine policy IT sets. Codegen also writes every file in `policy/` from it: ADMX and ADML, a macOS configuration profile and a sample `policy.json`. Each setting has an `x-display-name`, what Group Policy shows, and a list is a `$ref` to `Strings`, so that its type tells not set from empty | E2 |
| `ipc/fdc3/` (copied from FINOS) | `qordia_types::fdc3`: the FDC3 Desktop Agent Communication Protocol messages (Rust only; TypeScript uses `@finos/fdc3-schema`) | M2 |
