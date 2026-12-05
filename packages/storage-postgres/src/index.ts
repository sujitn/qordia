/**
 * Keeps the documents of `@qordia/storage-server` in Postgres 13 or later, in the tables of the
 * Rust state service, so the two can share a database. Set `QORDIA_POSTGRES_URL`, such as
 * `postgres://user:password@host/database?sslmode=verify-full`. It makes its tables if they are not
 * there.
 *
 * @packageDocumentation
 */
import pg from 'pg';

import {
  type CreateProvider,
  type Placed,
  type StorageProvider,
  scanFrom,
  scanPage,
} from '@qordia/storage-provider-kit';

import { CREATE, ID, LIST, READ, REMOVE, REPLACE, TABLES } from './generated/sql';

/** Documents in Postgres, with the SQL of the Rust service but for `scan`. */
class PostgresProvider implements StorageProvider {
  readonly #pool: pg.Pool;

  constructor(pool: pg.Pool) {
    this.#pool = pool;
  }

  async id() {
    const { rows } = await this.#pool.query<{ id: string }>(ID);
    const [row] = rows;
    if (row === undefined) throw new Error('the service table has no row');
    return row.id;
  }

  async get(namespace: string, key: string) {
    const { rows } = await this.#pool.query<{ etag: string; document: string }>(READ, [
      namespace,
      key,
    ]);
    return rows[0] ?? null;
  }

  async put(namespace: string, key: string, document: string, ifMatch: string | null) {
    const { rows } =
      ifMatch === null
        ? await this.#pool.query<{ etag: string }>(CREATE, [namespace, key, document])
        : await this.#pool.query<{ etag: string }>(REPLACE, [namespace, key, document, ifMatch]);
    return rows[0] ?? ('conflict' as const);
  }

  async delete(namespace: string, key: string, ifMatch: string) {
    const { rowCount } = await this.#pool.query(REMOVE, [namespace, key, ifMatch]);
    return rowCount === 1 ? ('deleted' as const) : ('conflict' as const);
  }

  async list(namespace: string, after: string | null, limit: number) {
    const { rows } = await this.#pool.query<{ key: string; etag: string }>(LIST, [
      namespace,
      after ?? '',
      limit,
    ]);
    return rows;
  }

  async scan(cursor: string | null, limit: number) {
    const sql = `SELECT place, key FROM documents WHERE (place, key) > ($1, $2)
      ORDER BY place, key LIMIT $3`;
    const { rows } = await this.#pool.query<Placed>(sql, [...scanFrom(cursor), limit]);
    return scanPage(rows, limit);
  }

  close() {
    return this.#pool.end();
  }
}

/** The provider for the database at `QORDIA_POSTGRES_URL`. */
const create: CreateProvider = async (env) => {
  const url = env['QORDIA_POSTGRES_URL'];
  if (!url) throw new Error('QORDIA_POSTGRES_URL is not set');
  // Idle connections stay as long as the Rust service keeps its own.
  const pool = new pg.Pool({
    connectionString: url,
    connectionTimeoutMillis: 15_000,
    idleTimeoutMillis: 600_000,
    statement_timeout: 30_000,
  });
  // An idle connection that breaks is replaced at the next query, which says what went wrong.
  pool.on('error', () => undefined);
  try {
    await pool.query(TABLES);
  } catch (error) {
    await pool.end();
    throw error;
  }
  return new PostgresProvider(pool);
};
export default create;
