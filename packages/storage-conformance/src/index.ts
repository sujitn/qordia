/**
 * Checks that a storage service speaks the Qordia Storage Protocol v1 (`schemas/state-api.yaml`),
 * over HTTP, as two of its users: documents, conditions, isolation, limits and streams of
 * changes. A service in any language can run it with `npx @qordia/storage-conformance`.
 *
 * @packageDocumentation
 */
import { DOCUMENTS } from './documents';
import { EVENTS } from './events';
import { LIMITS } from './limits';
import { type Result, type ServiceUnderTest, run } from './service';

export { type TestIssuer, testIssuer } from './issuer';
export type { Result, ServiceUnderTest } from './service';

/** Runs every check on `service`, and removes what they wrote. */
export function checkService(service: ServiceUnderTest): Promise<Result[]> {
  return run(service, { ...DOCUMENTS, ...LIMITS }, EVENTS);
}
