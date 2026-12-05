import { type Server, createServer } from 'node:http';
import type { AddressInfo } from 'node:net';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { type TestIssuer, checkService, testIssuer } from './index';

let issuer: TestIssuer;
let proxy: Server;
let url = '';
beforeAll(async () => {
  issuer = await testIssuer();
  // What a proxy answers when the service behind it is down.
  proxy = createServer((_, response) => {
    response.writeHead(502, { 'content-type': 'text/html' }).end('<h1>Bad Gateway</h1>');
  });
  await new Promise<void>((resolve) => proxy.listen(0, '127.0.0.1', resolve));
  url = `http://127.0.0.1:${String((proxy.address() as AddressInfo).port)}/`;
});
afterAll(async () => {
  proxy.closeAllConnections();
  proxy.close();
  await issuer.close();
});

describe('checkService', () => {
  it('fails every check of what is no storage service, and skips those of streams', async () => {
    const results = await checkService({
      url,
      token: await issuer.token('alice', 'qordia.state'),
      otherToken: await issuer.token('bob', 'qordia.state'),
    });
    const outcomes = new Set(results.map(({ outcome }) => outcome));
    expect(outcomes).toEqual(new Set(['failed', 'skipped']));
    expect(results.filter(({ outcome }) => outcome === 'skipped')).toHaveLength(2);
    expect(results.find(({ outcome }) => outcome === 'failed')?.error).toContain('502');
  });
});

describe('testIssuer', () => {
  it('serves its discovery document and keys, and nothing else', async () => {
    const discovery = await fetch(`${issuer.issuer}/.well-known/openid-configuration`);
    expect(await discovery.json()).toMatchObject({ issuer: issuer.issuer });
    expect((await fetch(`${issuer.issuer}/keys`)).status).toBe(200);
    expect((await fetch(`${issuer.issuer}/token`)).status).toBe(404);
  });
});
