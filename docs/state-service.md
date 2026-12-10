# The state service

The state service keeps users' layouts and state, so they follow each user from computer to computer.
A desk works without it, and then keeps them on the computer only.

This one keeps them in Postgres. Any other service that follows `schemas/state-api.yaml` will do too:
it replaces documents on condition, and the desks do the rest (ADR 0007). To keep them in another
database, see [Storage in your own database](storage-server.md).

Desks send each edit within seconds, and look for those from other computers at least every minute.
Edits made offline wait on the computer.

## Run it

With Docker, from the root of the repository:

```sh
cp .env.example .env   # then fill it in
docker compose --env-file .env -f services/state-server/compose.yaml up
```

It listens on port 8787 of this computer. Desks on other computers need HTTPS, so put a reverse proxy
in front of it. A segment of a path can be 342 characters long, so a proxy on IIS or HTTP.sys needs
`UrlSegmentMaxLength` raised from its default of 260.

A desk uses a connection again only within a second of its last request, so a proxy or load
balancer in front must keep an idle connection open for longer than that.

Without Docker, `cargo run -p qordia-state-server` takes these settings from the environment:

| Setting | What it is |
|---|---|
| `DATABASE_URL` | The Postgres database, such as `postgres://user:password@host/database`. The service makes its tables |
| `QORDIA_ISSUER` | The sign-in provider that the desks use, exactly as in their manifests |
| `QORDIA_AUDIENCE` | The `aud` of the access tokens for this service. Give it its own, not the desk's client id |
| `QORDIA_LISTEN` | Where to listen, such as `127.0.0.1:8787` |

Access tokens must be JWTs, signed with RS256, PS256 or ES256. Who the user is comes from the token,
so nobody reads or changes the documents of another user.

The service logs on standard error. On standard output it writes an audit record, one line of JSON,
for each document it writes or deletes, and for each write or delete it refuses: who, from the
verified token, the desk and the place, never the document or the token (see `docs/telemetry.md`).

## Restore a backup

After you restore a backup of the database, give the documents a new name, and restart the service:

```sql
DELETE FROM service;
```

The desks then send theirs again. Without it, they delete what they made after the backup.
