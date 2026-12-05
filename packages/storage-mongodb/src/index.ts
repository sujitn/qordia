/**
 * Keeps the documents of `@qordia/storage-server` in MongoDB 6 or later. Set `QORDIA_MONGODB_URL`
 * to a connection string that names the database, such as
 * `mongodb://user:password@host/qordia?authSource=admin`. It makes its indexes.
 *
 * @packageDocumentation
 */
import { randomUUID } from 'node:crypto';

import { type Collection, MongoClient, MongoServerError } from 'mongodb';

import {
  type CreateProvider,
  type Placed,
  type StorageProvider,
  scanFrom,
  scanPage,
} from '@qordia/storage-provider-kit';

/** A document, with the place and key it is at. */
interface Row {
  readonly place: string;
  readonly key: string;
  readonly etag: string;
  readonly document: string;
}

/** The one record of the service, with its id. */
interface Service {
  readonly _id: 'service';
  readonly id: string;
}

/** What MongoDB says when a key is already there. */
const DUPLICATE = 11000;
/** The index that a list reads, without reading the documents. */
const LISTED = 'qordia_place_key_etag';

/**
 * Documents in MongoDB. Strings sort by their bytes of UTF-8 when no collation is set, as here.
 */
class MongoProvider implements StorageProvider {
  readonly #client: MongoClient;
  readonly #documents: Collection<Row>;
  readonly #service: Collection<Service>;

  constructor(client: MongoClient) {
    this.#client = client;
    this.#documents = client.db().collection<Row>('qordia_documents');
    this.#service = client.db().collection<Service>('qordia_service');
  }

  /** Makes the indexes and the service's id, if they are not there. */
  async make() {
    await this.#documents.createIndexes([
      { key: { place: 1, key: 1 }, unique: true, name: 'qordia_place_key' },
      { key: { place: 1, key: 1, etag: 1 }, name: LISTED },
    ]);
    try {
      const id = { $setOnInsert: { id: randomUUID() } };
      await this.#service.updateOne({ _id: 'service' }, id, { upsert: true });
    } catch (error) {
      // Another server made it first.
      if (!(error instanceof MongoServerError && error.code === DUPLICATE)) throw error;
    }
  }

  async id() {
    const service = await this.#service.findOne({ _id: 'service' });
    if (service === null) throw new Error('the service has no id');
    return service.id;
  }

  async get(namespace: string, key: string) {
    const projection = { _id: 0, etag: 1, document: 1 };
    return this.#documents.findOne<Pick<Row, 'etag' | 'document'>>(
      { place: namespace, key },
      { projection },
    );
  }

  async put(namespace: string, key: string, document: string, ifMatch: string | null) {
    const etag = randomUUID();
    if (ifMatch !== null) {
      const at = { place: namespace, key, etag: ifMatch };
      const { matchedCount } = await this.#documents.updateOne(at, { $set: { etag, document } });
      return matchedCount === 1 ? { etag } : ('conflict' as const);
    }
    try {
      await this.#documents.insertOne({ place: namespace, key, etag, document });
      return { etag };
    } catch (error) {
      if (error instanceof MongoServerError && error.code === DUPLICATE) return 'conflict' as const;
      throw error;
    }
  }

  async delete(namespace: string, key: string, ifMatch: string) {
    const { deletedCount } = await this.#documents.deleteOne({
      place: namespace,
      key,
      etag: ifMatch,
    });
    return deletedCount === 1 ? ('deleted' as const) : ('conflict' as const);
  }

  list(namespace: string, after: string | null, limit: number) {
    return this.#documents
      .find({ place: namespace, key: { $gt: after ?? '' } })
      .sort({ key: 1 })
      .hint(LISTED)
      .limit(limit)
      .project<{ key: string; etag: string }>({ _id: 0, key: 1, etag: 1 })
      .toArray();
  }

  async scan(cursor: string | null, limit: number) {
    const [place, key] = scanFrom(cursor);
    const rows = await this.#documents
      .find({ $or: [{ place: { $gt: place } }, { place, key: { $gt: key } }] })
      .sort({ place: 1, key: 1 })
      .limit(limit)
      .project<Placed>({ _id: 0, place: 1, key: 1 })
      .toArray();
    return scanPage(rows, limit);
  }

  close() {
    return this.#client.close();
  }
}

/** The provider for the database of `QORDIA_MONGODB_URL`. */
const create: CreateProvider = async (env) => {
  const url = env['QORDIA_MONGODB_URL'];
  if (!url) throw new Error('QORDIA_MONGODB_URL is not set');
  // Without one, the driver would use the database `test`.
  if (!/^mongodb(\+srv)?:\/\/[^/]+\/[^?]/.test(url)) {
    throw new Error('QORDIA_MONGODB_URL names no database');
  }
  const client = new MongoClient(url, {
    maxPoolSize: 10,
    serverSelectionTimeoutMS: 15_000,
  });
  const provider = new MongoProvider(client);
  try {
    await client.connect();
    await provider.make();
  } catch (error) {
    await client.close();
    throw error;
  }
  return provider;
};
export default create;
