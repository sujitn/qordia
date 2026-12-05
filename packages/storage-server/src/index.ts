/**
 * A Qordia storage service: the Storage Protocol v1 (`schemas/state-api.yaml`) over HTTPS, with
 * the documents in the database of a provider. It checks tokens, limits and the shape of documents;
 * desks decide which edit wins. `qordia-storage-server` runs it from environment variables.
 *
 * @packageDocumentation
 */
export { type StorageServerOptions, createStorageServer } from './server';
