---
'@qordia/storage-server': minor
---

The storage server writes an audit record, one line of JSON on stdout, for each document it writes
or deletes and each write or delete it refuses: the user from the verified token, the desk and the
place, never the document or the token. `createStorageServer` takes an `audit` option to hear them
instead (see `docs/telemetry.md`). A write or delete that the database takes too long over is now
refused with the code `timeout`, not `unavailable`, still as 503, since the database may still
finish it.
