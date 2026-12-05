# 0008: Pluggable storage

- Status: accepted
- Date: 2026-12-05
- Milestone: E12
- Changes: M5's `schemas/state-api.yaml`, where keys go in the path percent-encoded, and ADR 0007,
  where `theme` waits for E5

## Context

Companies want layouts and state in a database they already run: Postgres, SQL Server, MongoDB or
an S3 bucket. Desks must not hold that database's credentials or connect to it. They call a storage
service over HTTPS with the user's access token, as they do in M5.

M5 already left every decision about a document to the desk (ADR 0007), so a service only has to
replace a document on condition. E12 freezes that protocol and lets anyone serve it, with no Rust
installed anywhere.

## Decision

### Storage Protocol v1 is frozen

`schemas/state-api.yaml` is version 1.0.0. It only grows in ways old desks and services ignore.
Before freezing it:

- **Text in a path or query is base64url** of its UTF-8, without padding. Keys of apps' state all
  have slashes (`app/<app>/<name>`). With default settings, Tomcat and Spring Security refuse an
  encoded slash, Apache answers 404, and ASP.NET Core leaves it encoded in route values. The companies
  most likely to write their own service use those. Nobody runs Qordia yet, so M5's paths change.
  `qordia-workspace` has the codec (`to_segment`, `from_segment`), which reads only the one
  base64url spelling of each text. A segment can be 342 characters, over the default limit of IIS
  and HTTP.sys, so the protocol says to raise it there.
- **`theme` is a kind now**, as a kind added later would break services that check the list. Desks
  sync it, and it stays empty until E5. The scopes and kinds are listed once, in `state.v1.json`, and
  Rust does not build if one there has no `SyncedKind`.
- **The rules are written down**: keys, desks, 4 MiB, 120 levels, 1024 documents in a place, 256 in a
  page in byte order. A key or desk that is too long is malformed (400), not too large.
- **ETags**: two versions share one only if their bytes are the same, which S3's ETags are. A desk's
  marks only go wrong if different bytes shared one.
- **Members**: a service keeps `revision.at`, `revision.by` and `value` as they are, and may drop
  other members, as the Rust service does.
- **Streams**: at most `Limit::LiveStreamsPerUser` (16) for each user, then 429.
- **No `machine` scope**: a service cannot tell a machine from a user's token. It can come with E3's
  device certificates, as a capability.

### Two ways to serve it

- **Option A**: `@qordia/storage-server` (Node.js) with a provider package for the database. Each
  provider implements the `StorageProvider` interface of `@qordia/storage-provider-kit`. First-party
  providers: Postgres, SQL Server, MongoDB and S3. MySQL and Azure Blob come next.
- **Option B**: the company's own service, in any language, proven with
  `@qordia/storage-conformance`. `examples/storage-python` is one.

The Rust service (`services/state-server`) stays as the reference, and passes the same suite.

### The provider interface

A provider stores JSON text by namespace and key, and replaces or deletes it only if its ETag is
the expected one. The namespace is a string that the server makes from the token and the path, the
same text as Rust's `Place`, so both servers can share one database. Providers only keep namespaces
apart, so they get no other part of it. `scan` pages through every document's location for
`qordia storage export`, and every provider has it, so every service can move its documents. The
interface has no `watch`: the server tells desks of changes itself, and desks also look every
minute, which covers services with several replicas. `checkProvider` of the kit is the contract
that every provider passes against its real database. A provider package's default export is a
`CreateProvider`, which makes the provider from the environment, so the server loads any of them by
name (`QORDIA_STORAGE_PROVIDER`).

- **Postgres** runs the SQL of the Rust adapter, from its files, which `cargo xtask codegen` copies
  into the provider, so the two services can share a database;
  `pnpm test:storage` writes through one and reads and replaces through the other.
- **SQL Server** keeps text as `varchar` in `Latin1_General_100_BIN2_UTF8`, so keys sort by their
  bytes, and converts each parameter to it in SQL, as drivers send text as UTF-16.
- **MongoDB** sets no collation, so strings sort by their bytes, and a unique index on the place
  and key makes a create conditional.
- **S3** names each object with base32hex of the namespace and of the key, which sorts as their
  bytes do, each cut into parts of 250 characters, as MinIO takes no longer part, and ended with
  `-`, as MinIO refuses an object whose name is the folder of another. Every write is a conditional
  `PutObject`. MinIO ignores `If-Match` on `DeleteObject`, so a delete writes an empty object on
  condition instead, which reads as nothing and is written over on condition. An ETag is the hash
  of the bytes, so a write that changes no byte keeps it. AWS has honoured `If-Match` on
  `DeleteObject` since 2025; once MinIO, the store the tests run on, does too, a delete can remove
  the object, and lists no longer page through the empty ones.

A service refuses a body that a desk could not read with serde, though `JSON.parse` can: a name
twice in the document or its `revision`, an `at` not written as an integer of 64 bits, a number too
large for a double, or half of a surrogate pair. The Node server finds names and `at` in one scan
of the text, then walks what `JSON.parse` made; a reviver of `JSON.parse` would make a large body
take ten times as long. Like serde, it answers 400 for a `value` more than 126 levels deep, which is
too deep (413) for the protocol anyway.

### The server

- It trusts one issuer (`QORDIA_ISSUER`) and one audience (`QORDIA_AUDIENCE`), with the token rules of
  the Rust service. `QORDIA_JWKS_URL` is optional, as the issuer's discovery document names the keys.
  The issuer is required, because some providers sign tokens for other tenants with the same keys.
- The user comes from the token only, and the provider only sees the namespace the server made, so
  no URL reaches another user's documents.
- The protocol's limits and checks for its documents are generated from `qordia_core::Limit` and
  `schemas/` into `@qordia/protocol/storage`. `xtask` reads the limits from `limits.rs` rather than
  linking `qordia-core`, which links the code that codegen writes, and `cargo xtask check codegen`
  fails unless `state-api.yaml` states each of them as `Limit` has it. The key and desk rules are
  pinned to Rust's by the conformance suite.
- Only "401 before anything else" is pinned among the refusals, so an honest service that checks in
  another order passes.

### The desk

- No database client is in the runtime. An `xtask` check fails the build if one gets in.
- `state.remote.kinds`, to send one kind to another service, such as layouts to one and state to
  another, is not built yet (BUILD_PLAN, E6).
- `state.local.mode` is `cache` (the default) or `memory`, which keeps nothing of the state on disk.
  What pages store is outside it.

## Other milestones

| Milestone | What E12 leaves for it |
|---|---|
| E2 | Policy can lock `state.remote` and `state.local.mode` |
| E3 | A `machine` scope, with device certificates |
| E4 | The server writes audit events. Until then it logs one line for each request, without tokens, keys or documents |
| E5 | Theme documents in the `theme` kind |
| E6 | Team writes by role. Until then the team scope is read-only. Routing by kind. With `memory`, pages' storage off the disk too |
| E9 | One sync before the desk quits or signs out |
| M8 | `qordia storage serve`, `test`, `export` and `import` |
| After the pilot | The MySQL and Azure Blob providers |

## Consequences

- Desks and services of M5 do not talk to those of E12. Nobody runs either yet.
- A server with several replicas tells desks of a change only if they listen on the same replica.
  The others see it within a minute.
- `state.local.mode: off` waits until something needs it.
