// A sign-in provider for development and tests: an OpenID Connect server on this computer, where
// any name signs in, with any password. `pnpm dev` starts it.
import { pathToFileURL } from 'node:url';

import { Provider } from 'oidc-provider';

const PORT = 47801;
/** Names the state service. */
const STATE = 'urn:qordia:state';

/**
 * A provider for desks with the client id `desk`, to listen at `issuer`.
 * @param {string} issuer
 * @param {(user: string) => boolean} [knows] whether a user may use it
 */
export function createProvider(issuer, knows = () => true) {
  const provider = new Provider(issuer, {
    clients: [
      {
        client_id: 'desk',
        application_type: 'native',
        token_endpoint_auth_method: 'none',
        grant_types: ['authorization_code', 'refresh_token'],
        redirect_uris: ['http://localhost/callback'],
      },
    ],
    scopes: ['openid', 'offline_access', 'profile', 'trades.read', 'prices.read'],
    claims: { profile: ['name'] },
    rotateRefreshToken: true,
    features: {
      revocation: { enabled: true },
      resourceIndicators: {
        enabled: true,
        // A sign-in is for both. A token with the scope `state` is for the state service, and others
        // are for no one in particular.
        defaultResource: (context, _client, oneOf) => {
          const state = context.oidc.requestParamScopes.has('state');
          return oneOf ? (state ? STATE : undefined) : [STATE, 'urn:qordia:apps'];
        },
        getResourceServerInfo: () => ({
          scope: 'state',
          audience: 'state',
          accessTokenFormat: 'jwt',
        }),
      },
    },
    findAccount: (_context, id) => {
      const claims = { sub: id, name: `Test user ${id}` };
      return knows(id) ? { accountId: id, claims: () => claims } : undefined;
    },
  });
  // Others give a refresh token without `prompt=consent`, which the desk does not send.
  provider.use((context, next) => {
    if (context.path === '/auth') {
      const { prompt = '' } = context.query;
      context.query = { ...context.query, prompt: `${String(prompt)} consent`.trim() };
    }
    return next();
  });
  return provider;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const issuer = `http://localhost:${String(PORT)}`;
  const server = createProvider(issuer).listen(PORT, 'localhost', () => {
    console.log(`The test sign-in provider is at ${issuer}. Any name and password signs in.`);
  });
  server.on('error', (error) => {
    // Another desk in development has started it.
    console.log(`The test sign-in provider has not started: ${error.message}`);
  });
}
