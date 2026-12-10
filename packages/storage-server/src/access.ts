import { type JWTVerifyGetKey, createRemoteJWKSet, errors, jwtVerify } from 'jose';

import { userKey } from '@qordia/storage-provider-kit';

import { Refusal, unavailable } from './refusal';

/** Who sent a request. */
export interface Who {
  /** The user's key, as the Rust stores know them. */
  readonly user: string;
  /** The user's id at the sign-in provider (`sub`), as audit records name them. */
  readonly id: string;
  /** When the token stops being good, in milliseconds since 1970. */
  readonly until: number;
}

/** How far the clocks of the service and the sign-in provider may be apart, in seconds. */
const SKEW = 60;
/** How long the service waits before it asks again for keys that it could not have, in ms. */
const RETRY = 60_000;
/** The algorithms a provider may sign with. All use a key pair. */
const ALGORITHMS = ['RS256', 'PS256', 'ES256'];
/** What jose says of tokens rather than of keys that it could not fetch. */
const TOKEN_ERRORS = [
  errors.JWSInvalid,
  errors.JWTInvalid,
  errors.JWSSignatureVerificationFailed,
  errors.JWTExpired,
  errors.JWTClaimValidationFailed,
  errors.JWKSNoMatchingKey,
  errors.JWKSMultipleMatchingKeys,
  errors.JOSEAlgNotAllowed,
  errors.JOSENotSupported,
];

/**
 * Checks access tokens as the Rust service does: signed by a key of `issuer`, for `audience`, and
 * good now. The keys are at `keys`, or where the issuer's discovery document says.
 */
export function access(issuer: string, audience: string, keys?: string) {
  let found: Promise<JWTVerifyGetKey> | undefined;
  let retry: NodeJS.Timeout | undefined;
  const signers = () => (found ??= discover(issuer, keys));
  // Others go on without keys meanwhile, so bad requests cannot flood the provider.
  const forget = () => {
    retry ??= setTimeout(() => {
      found = retry = undefined;
    }, RETRY).unref();
  };
  return async (authorization: string | undefined): Promise<Who> => {
    const token = authorization?.startsWith('Bearer ') ? authorization.slice(7) : undefined;
    if (token === undefined) {
      throw new Refusal(401, 'unauthenticated', 'the request has no access token');
    }
    try {
      const { payload } = await jwtVerify(token, await signers(), {
        issuer,
        audience,
        algorithms: ALGORITHMS,
        clockTolerance: SKEW,
        requiredClaims: ['sub', 'exp', 'iat'],
      });
      const { sub = '', exp = 0, iat = 0 } = payload;
      if (iat > Date.now() / 1000 + SKEW) {
        throw new Refusal(401, 'unauthenticated', 'the token has the wrong issue time');
      }
      return { user: userKey(issuer, sub), id: sub, until: exp * 1000 };
    } catch (error) {
      throw refusal(error, forget);
    }
  };
}

/** What `error` means for the request. Forgets the keys if they could not be had. */
function refusal(error: unknown, forget: () => void): Refusal {
  if (error instanceof Refusal) return error;
  if (TOKEN_ERRORS.some((kind) => error instanceof kind)) {
    return new Refusal(401, 'unauthenticated', `the token cannot be trusted: ${String(error)}`);
  }
  forget();
  return unavailable(`no keys from the sign-in provider: ${String(error)}`);
}

/** The issuer's keys, at `keys` or where its discovery document says. */
async function discover(issuer: string, keys?: string): Promise<JWTVerifyGetKey> {
  const options = { timeoutDuration: 15_000, cooldownDuration: 60_000, cacheMaxAge: 3_600_000 };
  if (keys !== undefined) {
    return createRemoteJWKSet(new URL(keys), options);
  }
  const at = `${issuer.replace(/\/+$/, '')}/.well-known/openid-configuration`;
  const response = await fetch(at, { signal: AbortSignal.timeout(15_000) });
  const document = (await response.json()) as { issuer?: unknown; jwks_uri?: unknown };
  if (document.issuer !== issuer || typeof document.jwks_uri !== 'string') {
    throw new Error(`${at} is not the discovery document of ${issuer}`);
  }
  const url = new URL(document.jwks_uri);
  const local = ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname);
  if (url.protocol !== 'https:' && !local) {
    throw new Error(`the keys of ${issuer} are not on HTTPS`);
  }
  return createRemoteJWKSet(url, options);
}
