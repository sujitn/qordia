/**
 * Keeps the documents of `@qordia/storage-server` in SQL Server 2019 or later, or Azure SQL. Set
 * `QORDIA_SQLSERVER_CONNECTION` to a connection string, such as
 * `Server=host,1433;Database=qordia;User Id=qordia;Password=...;Encrypt=true`. It makes its tables.
 *
 * @packageDocumentation
 */
import sql from 'mssql';

import { Limit } from '@qordia/protocol/storage';
import {
  type CreateProvider,
  type Placed,
  type StorageProvider,
  longestNamespace,
  scanFrom,
  scanPage,
} from '@qordia/storage-provider-kit';

/** Text is UTF-8, and sorts by its bytes. */
const UTF8 = 'Latin1_General_100_BIN2_UTF8';
/** A parameter, which the driver sends as UTF-16, as UTF-8 text of at most `bytes` bytes. */
const utf8 = (name: string, bytes: number | 'max') =>
  `CAST(@${name} COLLATE ${UTF8} AS varchar(${String(bytes)}))`;
const PLACE = utf8('place', longestNamespace);
const KEY = utf8('key', Limit.keyBytes);
const DOCUMENT = utf8('document', 'max');
const ETAG = 'CONVERT(char(36), NEWID())';
const AT = `place = ${PLACE} AND [key] = ${KEY}`;

const TABLES = `
  IF OBJECT_ID(N'qordia_documents', N'U') IS NULL
    CREATE TABLE qordia_documents (
      place varchar(${String(longestNamespace)}) COLLATE ${UTF8} NOT NULL,
      [key] varchar(${String(Limit.keyBytes)}) COLLATE ${UTF8} NOT NULL,
      etag char(36) NOT NULL,
      document varchar(max) COLLATE ${UTF8} NOT NULL,
      CONSTRAINT qordia_documents_key PRIMARY KEY (place, [key])
    );
  IF OBJECT_ID(N'qordia_service', N'U') IS NULL
    CREATE TABLE qordia_service (
      [row] bit NOT NULL CONSTRAINT qordia_service_key PRIMARY KEY DEFAULT 1 CHECK ([row] = 1),
      id char(36) NOT NULL DEFAULT ${ETAG}
    );
  IF NOT EXISTS (SELECT 1 FROM qordia_service) INSERT INTO qordia_service DEFAULT VALUES;`;
/** Keeps servers that start at once from making the tables at once. */
const MAKING = `EXEC sp_getapplock @Resource = 'qordia_tables', @LockMode = 'Exclusive'`;
/** What SQL Server says when a key is already there. */
const DUPLICATE = new Set([2601, 2627]);

/** Documents in SQL Server. */
class SqlServerProvider implements StorageProvider {
  readonly #pool: sql.ConnectionPool;

  constructor(pool: sql.ConnectionPool) {
    this.#pool = pool;
  }

  /** A request with `parameters`, which are all text but `limit`. */
  #request(parameters: Readonly<Record<string, string | number>>) {
    const request = this.#pool.request();
    for (const [name, value] of Object.entries(parameters)) {
      request.input(name, typeof value === 'number' ? sql.Int : sql.NVarChar(sql.MAX), value);
    }
    return request;
  }

  async id() {
    const { recordset } = await this.#request({}).query<{ id: string }>(
      'SELECT id FROM qordia_service',
    );
    const [row] = recordset;
    if (row === undefined) throw new Error('the service table has no row');
    return row.id;
  }

  async get(namespace: string, key: string) {
    const { recordset } = await this.#request({ place: namespace, key }).query<{
      etag: string;
      document: string;
    }>(`SELECT etag, document FROM qordia_documents WHERE ${AT}`);
    return recordset[0] ?? null;
  }

  async put(namespace: string, key: string, document: string, ifMatch: string | null) {
    const request = this.#request({
      place: namespace,
      key,
      document,
      ...(ifMatch !== null && { ifMatch }),
    });
    try {
      const { recordset } = await request.query<{ etag: string }>(
        ifMatch === null
          ? `INSERT INTO qordia_documents (place, [key], etag, document) OUTPUT inserted.etag
              VALUES (${PLACE}, ${KEY}, ${ETAG}, ${DOCUMENT})`
          : `UPDATE qordia_documents SET etag = ${ETAG}, document = ${DOCUMENT}
              OUTPUT inserted.etag WHERE ${AT} AND etag = @ifMatch`,
      );
      return recordset[0] ?? ('conflict' as const);
    } catch (error) {
      if (error instanceof sql.RequestError && DUPLICATE.has(error.number ?? 0)) {
        return 'conflict' as const;
      }
      throw error;
    }
  }

  async delete(namespace: string, key: string, ifMatch: string) {
    const request = this.#request({ place: namespace, key, ifMatch });
    const { rowsAffected } = await request.query(
      `DELETE FROM qordia_documents WHERE ${AT} AND etag = @ifMatch`,
    );
    return rowsAffected[0] === 1 ? ('deleted' as const) : ('conflict' as const);
  }

  async list(namespace: string, after: string | null, limit: number) {
    const request = this.#request({ place: namespace, key: after ?? '', limit });
    const { recordset } = await request.query<{ key: string; etag: string }>(
      `SELECT TOP (@limit) [key], etag FROM qordia_documents
        WHERE place = ${PLACE} AND [key] > ${KEY} ORDER BY [key]`,
    );
    return recordset;
  }

  async scan(cursor: string | null, limit: number) {
    const [place, key] = scanFrom(cursor);
    const { recordset } = await this.#request({ place, key, limit }).query<Placed>(
      `SELECT TOP (@limit) place, [key] FROM qordia_documents
        WHERE place > ${PLACE} OR (place = ${PLACE} AND [key] > ${KEY}) ORDER BY place, [key]`,
    );
    return scanPage(recordset, limit);
  }

  close() {
    return this.#pool.close();
  }
}

/** Makes the tables, if they are not there, in one transaction. */
async function make(pool: sql.ConnectionPool): Promise<void> {
  const transaction = new sql.Transaction(pool);
  await transaction.begin();
  try {
    await new sql.Request(transaction).batch(`${MAKING};${TABLES}`);
    await transaction.commit();
  } catch (error) {
    await transaction.rollback().catch(() => undefined);
    throw error;
  }
}

/** The provider for the database of `QORDIA_SQLSERVER_CONNECTION`. */
const create: CreateProvider = async (env) => {
  const connection = env['QORDIA_SQLSERVER_CONNECTION'];
  if (!connection) throw new Error('QORDIA_SQLSERVER_CONNECTION is not set');
  const settings = sql.ConnectionPool.parseConnectionString(connection);
  const pool = new sql.ConnectionPool({
    ...settings,
    connectionTimeout: 15_000,
    requestTimeout: 30_000,
    pool: { ...settings.pool, max: 10 },
  });
  // A connection that breaks is replaced at the next request, which says what went wrong.
  pool.on('error', () => undefined);
  await pool.connect();
  try {
    await make(pool);
  } catch (error) {
    await pool.close();
    throw error;
  }
  return new SqlServerProvider(pool);
};
export default create;
