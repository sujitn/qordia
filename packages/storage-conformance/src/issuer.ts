import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';

import { SignJWT, exportJWK, generateKeyPair } from 'jose';

/** A sign-in provider on this computer, for tests. */
export interface TestIssuer {
  /** Its URL, which services trust as `QORDIA_ISSUER`. */
  readonly issuer: string;
  /** A token of the user `subject` for `audience`, good for an hour, with `claims` over those. */
  token(
    subject: string,
    audience: string,
    claims?: Readonly<Record<string, unknown>>,
  ): Promise<string>;
  /**
   * Tokens of `subject` that a service for `audience` must refuse: for another audience, expired,
   * issued in the future, and of another issuer.
   */
  badTokens(subject: string, audience: string): Promise<string[]>;
  close(): Promise<void>;
}

/**
 * Starts a sign-in provider that signs any token a test asks for, with a key that it makes as it
 * starts, and serves the discovery document and keys that services fetch.
 */
export async function testIssuer(): Promise<TestIssuer> {
  const { privateKey, publicKey } = await generateKeyPair('ES256');
  const key = { ...(await exportJWK(publicKey)), kid: 'test', alg: 'ES256', use: 'sig' };
  let issuer = '';
  const server = createServer((request, response) => {
    const documents: Record<string, unknown> = {
      '/.well-known/openid-configuration': {
        issuer,
        authorization_endpoint: `${issuer}/authorize`,
        token_endpoint: `${issuer}/token`,
        jwks_uri: `${issuer}/keys`,
      },
      '/keys': { keys: [key] },
    };
    const found = documents[request.url ?? ''];
    response.writeHead(found ? 200 : 404, { 'content-type': 'application/json' });
    response.end(JSON.stringify(found ?? {}));
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  issuer = `http://127.0.0.1:${String((server.address() as AddressInfo).port)}`;
  const token: TestIssuer['token'] = (sub, aud, claims = {}) => {
    const iat = Math.floor(Date.now() / 1000);
    const payload = { iss: issuer, sub, aud, iat, exp: iat + 3600, ...claims };
    return new SignJWT(payload).setProtectedHeader({ alg: 'ES256', kid: 'test' }).sign(privateKey);
  };
  return {
    issuer,
    token,
    badTokens: (sub, aud) => {
      const now = Math.floor(Date.now() / 1000);
      return Promise.all([
        token(sub, 'another-service'),
        token(sub, aud, { iat: now - 3600, exp: now - 120 }),
        token(sub, aud, { iat: now + 600 }),
        token(sub, aud, { iss: 'https://another.example' }),
      ]);
    },
    close: () => {
      server.closeAllConnections();
      return new Promise((resolve) =>
        server.close(() => {
          resolve();
        }),
      );
    },
  };
}
