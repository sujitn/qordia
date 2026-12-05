import { type CreateProvider, MemoryProvider } from '@qordia/storage-provider-kit';

const create: CreateProvider = (env) => {
  if (env['FIXTURE'] !== 'yes') throw new Error('FIXTURE is not set');
  return Promise.resolve(new MemoryProvider());
};
export default create;
