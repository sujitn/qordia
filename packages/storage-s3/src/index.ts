/**
 * Keeps the documents of `@qordia/storage-server` in an S3 bucket, or in a store that speaks S3
 * with conditional writes (`If-Match` and `If-None-Match` on `PutObject`), such as MinIO. Set
 * `QORDIA_S3_BUCKET`, and `QORDIA_S3_PREFIX`, a folder such as `qordia/`, to share it. For a store
 * other than AWS, `QORDIA_S3_ENDPOINT` is its URL. The region and the credentials come from the
 * usual settings of the AWS SDK, such as `AWS_REGION` and a role.
 *
 * A deleted document leaves an empty object behind: stores such as MinIO ignore conditions on
 * `DeleteObject`, so the provider writes nothing over the document, on condition, instead.
 *
 * @packageDocumentation
 */
import { randomUUID } from 'node:crypto';

import {
  GetObjectCommand,
  HeadObjectCommand,
  ListObjectsV2Command,
  PutObjectCommand,
  S3Client,
  type S3ClientConfig,
} from '@aws-sdk/client-s3';

import type { CreateProvider, StorageProvider } from '@qordia/storage-provider-kit';

import { PREFIX_BYTES, locationOf, objectName } from './names';

/**
 * The ETag of an empty object where ETags are MD5s, which no desk may name to change a deleted
 * document. Where they are not, as with SSE-KMS, desks never learn an empty object's ETag.
 */
const EMPTY = 'd41d8cd98f00b204e9800998ecf8427e';
/** How many pages of up to 1000 objects a list or scan reads at most, well within its time. */
const PAGES = 100;

/** What S3 says when a condition does not hold, or there is no such object. */
const REFUSALS = new Set([
  'NoSuchKey',
  'NotFound',
  'PreconditionFailed',
  'ConditionalRequestConflict',
]);
// 409, ConditionalRequestConflict, is AWS's answer to two conditional writes at once.
const refused = (error: unknown) => error instanceof Error && REFUSALS.has(error.name);

const unquoted = (etag = '') => etag.replaceAll('"', '');
const quoted = (etag: string) => `"${etag}"`;

/** Documents in a bucket, each in the object that `objectName` names. */
class S3Provider implements StorageProvider {
  readonly #s3: S3Client;
  readonly #bucket: string;
  readonly #prefix: string;

  constructor(s3: S3Client, bucket: string, prefix: string) {
    this.#s3 = s3;
    this.#bucket = bucket;
    this.#prefix = prefix;
  }

  #at(namespace: string, key?: string) {
    return objectName(this.#prefix, namespace, key);
  }

  /** Writes `body` at `key` on `condition`, and returns its ETag, or `undefined` if refused. */
  async #write(key: string, body: string, condition: { IfMatch: string } | { IfNoneMatch: '*' }) {
    const put = new PutObjectCommand({
      Bucket: this.#bucket,
      Key: key,
      Body: body,
      ContentLength: Buffer.byteLength(body),
      ...condition,
    });
    try {
      return unquoted((await this.#s3.send(put)).ETag);
    } catch (error) {
      if (refused(error)) return undefined;
      throw error;
    }
  }

  /** The text at `key`, with its ETag, or `null`. */
  async #read(key: string) {
    try {
      const got = await this.#s3.send(new GetObjectCommand({ Bucket: this.#bucket, Key: key }));
      return { text: (await got.Body?.transformToString('utf-8')) ?? '', etag: unquoted(got.ETag) };
    } catch (error) {
      if (refused(error)) return null;
      throw error;
    }
  }

  /** Names the documents, if nothing does yet. */
  async make() {
    await this.#write(`${this.#prefix}id`, randomUUID(), { IfNoneMatch: '*' });
  }

  async id() {
    const found = await this.#read(`${this.#prefix}id`);
    if (found === null) throw new Error('the bucket has no id');
    return found.text;
  }

  async get(namespace: string, key: string) {
    const found = await this.#read(this.#at(namespace, key));
    return found === null || found.text === '' ? null : { document: found.text, etag: found.etag };
  }

  async put(namespace: string, key: string, document: string, ifMatch: string | null) {
    const at = this.#at(namespace, key);
    let etag: string | undefined;
    if (ifMatch === null) {
      etag = await this.#write(at, document, { IfNoneMatch: '*' });
      // A deleted document's empty object is nothing.
      const deleted = etag === undefined ? await this.#deletedAt(at) : undefined;
      if (deleted !== undefined) etag = await this.#write(at, document, { IfMatch: deleted });
    } else if (ifMatch !== EMPTY) {
      etag = await this.#write(at, document, { IfMatch: quoted(ifMatch) });
    }
    return etag === undefined ? ('conflict' as const) : { etag };
  }

  /** The ETag of the empty object at `key`, if a delete left one there. */
  async #deletedAt(key: string) {
    try {
      const head = await this.#s3.send(new HeadObjectCommand({ Bucket: this.#bucket, Key: key }));
      return head.ContentLength === 0 ? head.ETag : undefined;
    } catch (error) {
      if (refused(error)) return undefined;
      throw error;
    }
  }

  async delete(namespace: string, key: string, ifMatch: string) {
    const written =
      ifMatch === EMPTY
        ? undefined
        : await this.#write(this.#at(namespace, key), '', { IfMatch: quoted(ifMatch) });
    return written === undefined ? ('conflict' as const) : ('deleted' as const);
  }

  async list(namespace: string, after: string | null, limit: number) {
    const from = after === null ? undefined : this.#at(namespace, after);
    const { found, last } = await this.#objects(this.#at(namespace), from, limit);
    if (last !== undefined && found.length < limit) {
      throw new Error('the place has too many deleted documents to list');
    }
    return found.map(({ key, etag }) => ({ key: locationOf(this.#prefix, key).key, etag }));
  }

  async scan(cursor: string | null, limit: number) {
    const { found, last } = await this.#objects(`${this.#prefix}d/`, cursor ?? undefined, limit);
    return { found: found.map(({ key }) => locationOf(this.#prefix, key)), cursor: last ?? null };
  }

  /**
   * Up to `limit` objects under `prefix` after `from` that are not empty, and the name of the last
   * object read, if it stopped before the end.
   */
  async #objects(prefix: string, from: string | undefined, limit: number) {
    const found: { key: string; etag: string }[] = [];
    let token: string | undefined;
    let last: string | undefined;
    for (let page = 0; page < PAGES; page += 1) {
      const listed = await this.#s3.send(
        new ListObjectsV2Command({
          Bucket: this.#bucket,
          Prefix: prefix,
          ...(token === undefined ? { StartAfter: from } : { ContinuationToken: token }),
        }),
      );
      for (const { Key = '', Size, ETag } of listed.Contents ?? []) {
        last = Key;
        if (Size !== 0) found.push({ key: Key, etag: unquoted(ETag) });
        if (found.length === limit) return { found, last };
      }
      if (listed.IsTruncated !== true) return { found, last: undefined };
      token = listed.NextContinuationToken;
    }
    return { found, last };
  }

  close() {
    this.#s3.destroy();
    return Promise.resolve();
  }
}

/** The settings of the S3 client in `env`, where it has them; the AWS SDK finds the rest. */
function settings(env: Readonly<Record<string, string | undefined>>): S3ClientConfig {
  const endpoint = env['QORDIA_S3_ENDPOINT'];
  const [accessKeyId, secretAccessKey] = [env['AWS_ACCESS_KEY_ID'], env['AWS_SECRET_ACCESS_KEY']];
  const sessionToken = env['AWS_SESSION_TOKEN'];
  const credentials = accessKeyId &&
    secretAccessKey && { accessKeyId, secretAccessKey, ...(sessionToken && { sessionToken }) };
  return {
    ...(env['AWS_REGION'] && { region: env['AWS_REGION'] }),
    ...(endpoint && { endpoint, forcePathStyle: true }),
    ...(credentials && { credentials }),
  };
}

/** The provider for `QORDIA_S3_BUCKET`. */
const create: CreateProvider = async (env) => {
  const bucket = env['QORDIA_S3_BUCKET'];
  if (!bucket) throw new Error('QORDIA_S3_BUCKET is not set');
  const prefix = env['QORDIA_S3_PREFIX'] ?? '';
  if (Buffer.byteLength(prefix) > PREFIX_BYTES || (prefix !== '' && !prefix.endsWith('/'))) {
    throw new Error(
      `QORDIA_S3_PREFIX is no folder, ended with /, of ${String(PREFIX_BYTES)} bytes`,
    );
  }
  const provider = new S3Provider(new S3Client(settings(env)), bucket, prefix);
  try {
    await provider.make();
  } catch (error) {
    await provider.close();
    throw error;
  }
  return provider;
};
export default create;
