# Why the desk never holds database credentials

A desk keeps its users' layouts and state with a storage service, over HTTPS, with the signed-in
user's access token (ADR 0008). It has no database driver, address, user, password, key or
connection string, and it never connects to a database. Those live only on the service.

## Why

Anything on a user's computer is the user's to read: files, the manifest, the memory of the runtime,
what its pages store. A database credential there would let any user of the desk, or any program
they run, read and change every user's documents, with nothing to tell who did it. It could not be
taken back from one user without changing it for all.

An access token is the user's own. It expires, it is for the one service its audience names, and
the identity provider can stop issuing it. The service finds out who the user is from it, so a
user reaches only their own documents.

## What is kept where

| Secret | Where it lives | Who can read it |
|---|---|---|
| Database credentials | The storage service's environment, which a Kubernetes Secret, Key Vault or Secrets Manager can fill. The S3 provider can use a cloud role instead | The service |
| Access token for the service | The runtime's memory | The runtime, which sends it to the service only. The service's scopes are in no app's manifest entry, so no app gets one |
| Refresh token | The runtime's memory, and the OS keyring between runs | The runtime ([Sign-in and tokens](auth.md)) |
| The service's address | The manifest's `state.remote.url` | Anyone who can read the manifest. It is not a secret |

## What the service checks

`@qordia/storage-server` and the Rust state service check the same things. The conformance suite
checks any other service for them, given tokens that it must refuse (`--bad-token`), such as expired
ones:

- **The token.** A JWT signed by a key of the configured issuer, with RS256, PS256 or ES256; the exact
  `iss`; the `aud` of `QORDIA_AUDIENCE`; `exp` and `iat`. Give the service an audience of its own,
  not the desk's client id, so that no other token of the user works there. A request without a good
  token gets `401` before anything else, or `503` while the issuer's keys cannot be had, so a
  stranger learns nothing of what is there.
- **The user.** It comes from the token's issuer and `sub`, never from the URL. A path that names
  another desk or key still reaches only this user's documents.
- **The team.** Team documents are read-only to desks until E6.
- **Limits.** The size, depth and number of documents are the generated limits that desks keep to
  as well. Each user has only so many streams of changes on each replica.

## How it is tested

- **No database client in the desk.** `cargo xtask check` fails if the shell or the runtime reaches a
  database client crate, such as `tokio-postgres`, `tiberius`, `mongodb` or the AWS SDK, through any
  of its dependencies.
- **No credential anywhere on the desk.** `pnpm test:state:sqlserver` runs the real runtime against
  the storage server and SQL Server in Docker, with a password that is random for each run. It saves,
  restores and works offline. Then it looks for the password and the database's address in the
  runtime's and the desk's folders, the manifest, WebView2's storage, every IPC message and page
  script, every request the desk sent the service, and the runtime's environment. It also finds marks
  of its own in the manifest, the desk's documents, the IPC messages, the requests and WebView2's
  storage, which proves that the scan reads them. CI runs the same test as `pnpm test:state`, with
  the server's memory provider, since its Windows runners cannot run the database. There it has no
  database credential to find, so only the marks are checked.
- **Users kept apart.** The conformance suite writes as one user, and reads, replaces and deletes as
  another, for a document, a list and a stream of changes. `pnpm test:storage` runs it against every first-party provider,
  the Rust service, and the sample service in Python.

## What this does not protect against

- **A user's own documents.** The user, and programs they run, can read and change what their desk
  keeps, on the computer and through the service with their token. Sensitive state, where apps keep
  secrets, never leaves the computer.
- **The service's host.** Whoever runs the service, or can read its secrets, reaches every document.
  Keep its credentials to the rights its provider needs, which are to read and write its tables once
  they are made.
- **A service that checks less.** A service of your own is only as safe as its checks. Run the
  conformance suite against it before any desk points at it.
