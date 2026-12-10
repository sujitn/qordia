import type { ServerResponse } from 'node:http';

import type { PlatformError } from '@qordia/protocol';

/** Why a request failed, as the service answers it. */
export class Refusal extends Error {
  constructor(
    readonly status: number,
    readonly code: PlatformError['code'],
    message: string,
  ) {
    super(message);
  }
}

export const malformed = (why: string) =>
  new Refusal(400, 'invalid_input', `the URL is malformed: ${why}`);
export const notFound = (what = 'there is no such document') => new Refusal(404, 'not_found', what);
export const unavailable = (why: string) => new Refusal(503, 'unavailable', why);

/** Answers `error` on `response`, logs what users should not see, and returns the refusal. */
export function refuse(
  response: ServerResponse,
  error: unknown,
  log: (line: string) => void,
): Refusal {
  const refusal = error instanceof Refusal ? error : unavailable(String(error));
  let { message } = refusal;
  if (refusal.status >= 500) {
    // It may say more of the database than users should know.
    log(`a request failed: ${message}`);
    message = 'the storage service has a problem';
  }
  if (response.headersSent) {
    response.destroy();
    return refusal;
  }
  const bearer = refusal.status === 401 ? { 'www-authenticate': 'Bearer' } : {};
  json(response, refusal.status, { code: refusal.code, message }, bearer);
  return refusal;
}

/** Answers `body` as JSON. */
export function json(
  response: ServerResponse,
  status: number,
  body: unknown,
  headers: Readonly<Record<string, string>> = {},
) {
  response.writeHead(status, { 'content-type': 'application/json', ...headers });
  response.end(JSON.stringify(body));
}
