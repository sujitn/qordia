// A TLS front for `pnpm test:network`, as a bank puts before a service that wants client
// certificates: it serves 127.0.0.1 and `state.qordia.test` with a certificate from the test CA,
// refuses a client without one from that CA, and passes each request on to a server over HTTP.
import { request as forward } from 'node:http';
import { createServer } from 'node:https';

import { listen } from '../runtime/launch.mjs';

/**
 * Serves `target` behind the front. `clients` has the subject of each connection's certificate, and
 * `refused` why each handshake failed.
 * @param {import('./certificates.mjs').Certificates} certificates
 * @param {string} target
 */
export async function serveFront(certificates, target) {
  const clients = /** @type {string[]} */ ([]);
  const refused = /** @type {string[]} */ ([]);
  const { pfx, passphrase, caPem } = certificates;
  const options = { pfx, passphrase, ca: [caPem], requestCert: true, rejectUnauthorized: true };
  const server = createServer(options, (request, response) => {
    const { method, headers, url = '' } = request;
    const outgoing = forward(`${target}${url}`, { method, headers }, (answer) => {
      response.writeHead(answer.statusCode ?? 502, answer.headers);
      answer.pipe(response);
    });
    outgoing.once('error', () => response.destroy());
    response.once('close', () => outgoing.destroy());
    request.pipe(outgoing);
  });
  server.on('secureConnection', (socket) => {
    clients.push(String(socket.getPeerCertificate().subject.CN));
  });
  server.on('tlsClientError', (error) => refused.push(error.message));
  const port = await listen(server);
  return {
    url: `https://127.0.0.1:${String(port)}`,
    clients,
    refused,
    close: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}
