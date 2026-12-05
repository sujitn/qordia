# A storage service in Python

A sample of Option B in [docs/storage-server.md](../../docs/storage-server.md): a storage service of
your own, in any language, that speaks the Qordia Storage Protocol v1
([schemas/state-api.yaml](../../schemas/state-api.yaml)) and passes `@qordia/storage-conformance`.
It is one file, `server.py`, on the Python standard library and PyJWT, and keeps documents in memory.

## Run it

Python 3.12 or later:

```sh
python -m venv .venv
.venv/bin/pip install -r requirements.txt      # .venv\Scripts\pip on Windows
QORDIA_ISSUER=https://login.example.com QORDIA_AUDIENCE=qordia.state .venv/bin/python server.py
```

| Setting | What it is |
|---|---|
| `QORDIA_ISSUER` | The sign-in provider of the desks, exactly as in their manifests. The service reads its discovery document |
| `QORDIA_AUDIENCE` | The `aud` of the access tokens for this service |
| `QORDIA_LISTEN` | Where to listen. `127.0.0.1:8787` unless set |

Then check it as two users, with their access tokens for the service:

```sh
npx @qordia/storage-conformance --url http://127.0.0.1:8787 --token <a user's token> \
  --other-token <another user's token>
```

It has no streams of changes, so the suite skips their checks. In this repository,
`node tools/storage/run.mjs python` makes a virtual environment, signs the tokens and runs the suite.

## What a real service adds

- A database. Keep each document's text as it came, and replace or delete it only if its ETag is
  still the one the desk sent, in one step (compare-and-swap), as `Store` does under its lock. Keep
  the `id` of `/v1/capabilities` with the documents: a new one tells desks that their documents are
  gone, so they send them all again.
- A web server or proxy in front that limits connections, how long a request may take, and, if
  clients send them, takes chunked bodies, which this one refuses.
- HTTPS, from the service or a proxy in front of it. Tokens must never cross a network in clear.
- If it adds `/v1/{desk}/events`, a limit on the streams each user has open, and `live: true` in
  `/v1/capabilities`.
