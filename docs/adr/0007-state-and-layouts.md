# 0007: Where state lives, and which edit wins

- Status: accepted
- Date: 2026-12-04
- Milestone: M5
- Changes: the manifest's `state` section, and ADR 0004, where exact placement waits for M5

## Context

M5 saves layouts and state on the user's machine, and on a state service so they follow the user.
E12 later lets companies bring their own service. It moves every conflict and migration decision
to the desk, so that a service only has to replace a document on condition. Building M5 another way
first would mean building the service twice.

## Decision

### The service compares and swaps, the desk decides

`schemas/state-api.yaml` is E12's protocol, version 1. The service never looks inside a document.
`qordia-workspace` decides which edit wins and migrates snapshots, and only the desk runs that part.
The service shares the rest of the crate: keys and places, limits, the `StateStore` port, its
compare-and-swap rule and the tests every store must pass.

### One port, three stores

`StateStore` reads, writes, removes and lists documents. A write names the ETag it replaces.

| Store | Crate | Used by |
|---|---|---|
| SQLite | `qordia-adapter-sqlite` | The desk, for every call from a page |
| HTTP | `qordia-adapter-http` | The desk's sync thread, with the user's access token |
| Postgres | `qordia-adapter-postgres` (new) | The state service |

Calls from pages only touch SQLite. One thread, which the shell starts, syncs the two, so a slow
network never holds up a page.

### Newer wins, and no edit is lost to a delete

Each document has a revision: when it was saved, and the desk that saved it. The time is always
later than that of the save it replaces, even if the machine's clock is behind. Of two edits made
apart, the newer one wins whole. Layouts and state keys are documents alike, so both follow this one
rule. A delete loses to an edit it had not seen.

After each sync the desk keeps a mark for each document: the ETags it had on both sides. What differs
from its mark has changed since, and a missing document with a mark was deleted. So the marks are the
offline queue. It takes changes to `Limit::UnsyncedDocuments` documents of each kind, and then a
change to another one fails with `limit_exceeded`.

The marks belong to one state service, which names itself with the `id` in its capabilities. A service
with a new id has lost the documents or is another one, so the desk sends all of its own again instead
of deleting them. A service that went back to a backup keeps its id, and gets newer edits back, but a
document made after the backup is deleted here too. So whoever restores a backup gives the service a
new id.

The team's documents are read-only, so the desk always takes the service's.

### When the desk syncs

When the user signs in, after an edit, when the service tells of a change, and otherwise every minute,
with two seconds between syncs. A sync takes the access token and the user it belongs to together, so
the documents of one user never go to the account of the next.

If the user has no last session with windows on this machine, the first layout waits for the first
sync, for five seconds at most. While a layout waits, for this or for windows to close, no app opens, as
it would be in the layout's way.

### What never leaves the machine

Sensitive keys, `machine` state, the last session and the marks live in places that have no path in
the protocol. The sync never lists them, and the HTTP store refuses them. A key stays sensitive from
its first write.

All local documents are kept for each user, so two users of one computer never see each other's.

The last session stays here, as two machines in use would keep replacing each other's.

### Restoring

- A window goes where it was on the monitor with the same area, or else the same name, or else the
  primary one. If that monitor has changed, or the window would be out of reach, `qordia-windows`
  moves it within the work area. The shell places it in physical pixels, so it is exact on monitors
  that scale differently.
- Windows get new instance ids. A saved context names its source's new instance, or only the app if
  that window is not in the snapshot.
- The channels hold exactly the contexts in the snapshot, so one that was cleared stays cleared.
- The desk looks for a layout in this order: the last session, the user's default, the team's, then
  `platform.startWorkspace`. An empty session counts as none.

The runtime also checks the monitors every tick, as the window library does not report changes, and
brings windows back from one that is gone.

### Tokens

`state.remote.scopes` names the scopes for the service. The runtime gets its own token with them from
the M4 broker, so the desk needs `auth`, and the scopes must be among `auth.scopes`.

## Other milestones

| Milestone | What M5 leaves for it |
|---|---|
| E2 | Policy can lock the `state` section |
| E3 | One builder makes every HTTP client in `qordia-adapter-http` |
| E5 | The protocol's `settings` and `theme` kinds are there (`theme` since E12, ADR 0008) |
| E6 | `rusqlite` can use SQLCipher. Team documents wait for admin publishing, so until then whoever runs the service adds them to its database |
| E12 | The protocol is there. Other services and the conformance suite build on it |

## Consequences

- A document deleted here before the mark of its first sync was written comes back once, such as after
  the answer to that sync got lost. Preventing it would take marks for what may have been sent, and a
  mistake there would delete documents.
- An edit made just before the user signs out or quits may wait here until they sign in again.
- The older of two edits made apart is gone. Version history is phase 2.
- An older runtime cannot restore a workspace saved by a newer one, or save over it. In a conflict, the
  one with the later `schemaVersion` wins. It does replace the last session, or it would never have
  one of its own.
- Maximised windows come back at their size, but not maximised.
- `state.url` goes, as nothing reads it and nobody runs Qordia yet.
