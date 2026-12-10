# Storage in your own database

Desks keep users' layouts and state with a storage service, over HTTPS, with the user's access
token. They never hold the credentials of a database or connect to one. You can run the service in
two ways (ADR 0008):

- **Option A**: `@qordia/storage-server`, on Node.js, with a provider package for your database.
- **Option B**: your own service, in any language, that passes `@qordia/storage-conformance`.

Both follow the Storage Protocol v1, `schemas/state-api.yaml`. The service checks tokens and limits,
and replaces a document only if it is the version the desk read. Desks decide which edit wins.
[Why the desk never holds database credentials](security/storage.md) has the security model.

## Option A: the storage server

```sh
npm install @qordia/storage-server <provider package>
QORDIA_STORAGE_PROVIDER=<provider package> QORDIA_ISSUER=https://login.example.com \
  QORDIA_AUDIENCE=qordia.state npx qordia-storage-server
```

`QORDIA_STORAGE_PROVIDER=memory` keeps documents in memory until the server stops, to try it out.

| Setting | What it is |
|---|---|
| `QORDIA_STORAGE_PROVIDER` | The provider package, installed beside the server, the path of a provider module, or `memory` |
| `QORDIA_ISSUER` | The sign-in provider that the desks use, exactly as in their manifests |
| `QORDIA_AUDIENCE` | The `aud` of the access tokens for this service. Give it its own, not the desk's client id |
| `QORDIA_JWKS_URL` | Where the issuer's keys are, if not where its discovery document says. Optional |
| `QORDIA_LISTEN` | Where to listen. `127.0.0.1:8787` unless set |
| `QORDIA_TLS_CERT`, `QORDIA_TLS_KEY` | Files of a certificate and its key, in PEM, to serve HTTPS. Without them, put a proxy with HTTPS in front |

Each provider package takes its own settings, such as the address of its database, from the
environment too:

| Provider | Settings |
|---|---|
| `@qordia/storage-postgres` | `QORDIA_POSTGRES_URL`, such as `postgres://user:password@host/database?sslmode=verify-full`. Postgres 13 or later. It uses the tables of the Rust service, so both can share a database |
| `@qordia/storage-sqlserver` | `QORDIA_SQLSERVER_CONNECTION`, such as `Server=host,1433;Database=qordia;User Id=qordia;Password=...;Encrypt=true`. SQL Server 2019 or later, or Azure SQL |
| `@qordia/storage-mongodb` | `QORDIA_MONGODB_URL`, such as `mongodb://user:password@host/qordia?authSource=admin`, naming the database. MongoDB 6 or later |
| `@qordia/storage-s3` | `QORDIA_S3_BUCKET`, and `QORDIA_S3_PREFIX`, a folder of at most 64 bytes such as `qordia/`, to share it. `QORDIA_S3_ENDPOINT` for a store other than AWS, such as MinIO, which needs conditional writes. The region and credentials come from the AWS SDK's own settings, such as `AWS_REGION` and a role |

Each makes its tables, or its indexes, if they are not there. After that, its user needs only to read
and write them. The S3 provider needs a bucket that is there, and leaves an empty object where it
deletes a document.

Access tokens must be JWTs, signed with RS256, PS256 or ES256. Who the user is comes from the token,
so nobody reads or changes the documents of another user. The team's documents are read-only to
desks until E6.

A segment of a path can be 342 characters long, so a proxy on IIS or HTTP.sys needs
`UrlSegmentMaxLength` raised from its default of 260.

A desk uses a connection again only within a second of its last request, so a proxy or load
balancer in front must keep an idle connection open for longer than that.

The server logs one line for each request: the method, the path with desks and keys as `*`, the
status and the time it took. When something goes wrong in the database, desks hear only that the
service has a problem, and the log says what it was.

On standard output too, the server writes an audit record, one line of JSON, for each document it
writes or deletes, and for each write or delete it refuses: who, from the verified token, the desk
and the place, never the document or the token (see `docs/telemetry.md`). `createStorageServer`
hands them to its `audit` option instead, if one is given; if that option throws, the server logs
it and goes on.

The server tells a desk of a change only if both are on the same replica. Desks on others see it
within a minute.

### In Docker or Kubernetes

The image has the server and the four providers above. Build it from the root of the repository, and
give it the same settings. It listens on port 8787:

```sh
docker build -f packages/storage-server/Dockerfile -t qordia-storage-server .
docker run -p 127.0.0.1:8787:8787 --env-file storage.env qordia-storage-server
```

For a provider of your own, install it in an image made from this one:

```dockerfile
FROM qordia-storage-server
USER root
RUN npm install my-provider
USER node
```

The Helm chart in `packages/storage-server/chart` runs the image you pushed to your registry. It
takes the provider's secret settings, such as `QORDIA_POSTGRES_URL`, from a Secret that you make, and
its `values.yaml` says what else it takes:

```sh
kubectl create secret generic qordia-storage --from-literal=QORDIA_POSTGRES_URL=postgres://...
helm install storage packages/storage-server/chart \
  --set image.repository=registry.example.com/qordia-storage-server --set image.tag=1.0.0 \
  --set provider=@qordia/storage-postgres --set secret=qordia-storage \
  --set issuer=https://login.example.com --set audience=qordia.state
```

The pods run as a user other than root, on a file system they cannot write. When told to stop, a
server lets the requests under way finish, for up to 10 seconds.

## Write a provider

A provider package's default export is a `CreateProvider` of `@qordia/storage-provider-kit`. The
server imports the package and calls it with the environment when it starts.

```ts
import type { CreateProvider } from '@qordia/storage-provider-kit';

const create: CreateProvider = async (env) => new MyProvider(env['MY_DATABASE_URL']);
export default create;
```

The provider keeps JSON text by namespace and key, and replaces or deletes it only if its ETag is
the one given. A database that sorts rows by namespace and key can make its `scan` pages and
cursors with `scanFrom` and `scanPage` of the kit. Test it against your real database with
`checkProvider` of the kit, which opens it twice and throws with the name of the first check that
fails:

```ts
import { checkProvider } from '@qordia/storage-provider-kit';

test('keeps documents as the server needs', () => checkProvider(() => create(process.env)));
```

## Option B: your own service

A service of your own follows `schemas/state-api.yaml`. [`examples/storage-python`](../examples/storage-python)
is one, in a file of Python, with what a real one adds. Check yours as two users:

```sh
QORDIA_TOKEN=<a user's token> QORDIA_OTHER_TOKEN=<another user's token> \
  npx @qordia/storage-conformance --url https://storage.example.com
```

It checks documents, conditions, isolation, limits and streams of changes, as two users, and removes
what it writes. Each `--bad-token` is a token the service must refuse, such as an expired one.
`pnpm test:storage` runs it against the services of this repository, on databases in Docker, and
against the sample in Python, which needs Python 3.12 or later.
