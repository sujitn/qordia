import { isAbsolute, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

import {
  type CreateProvider,
  MemoryProvider,
  type StorageProvider,
} from '@qordia/storage-provider-kit';

/**
 * The provider `name` makes from `env`: `memory`, a package installed beside the server, or the
 * path of a module, which a package's default export or a module's makes.
 */
export async function loadProvider(
  name: string,
  env: Readonly<Record<string, string | undefined>>,
): Promise<StorageProvider> {
  if (name === 'memory') {
    return new MemoryProvider();
  }
  const local = name.startsWith('.') || isAbsolute(name);
  const module = (await import(local ? pathToFileURL(resolve(name)).href : name)) as {
    default?: CreateProvider;
  };
  if (typeof module.default !== 'function') {
    throw new Error(`${name} has no provider as its default export`);
  }
  return module.default(env);
}
