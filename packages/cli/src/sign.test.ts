import { createPublicKey, generateKeyPairSync, type KeyObject } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { calculateJwkThumbprint, flattenedVerify, importJWK, type JWK } from 'jose';
import { afterAll, describe, expect, it } from 'vitest';

import { checkPlace, signDesk, writeKey } from './sign';

const TRADING = 'https://desks.acme.example/trading/';
const MANIFEST = Buffer.from('{"platform":{"id":"acme-trading"}}\n');
/** The order of P-256: a signature whose S is over half of it is "high". */
const ORDER = 0xffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551n;
/** Made once with the built command, and checked by the runtime's own tests too. */
const FIXTURES = new URL('../../../crates/qordia-policy/tests/fixtures/', import.meta.url);

const folder = mkdtempSync(join(tmpdir(), 'qordia-sign-'));
afterAll(() => {
  rmSync(folder, { recursive: true, force: true });
});

/** A new file in the test's folder holding `bytes`. */
function file(name: string, bytes: string | Buffer): string {
  const path = join(folder, name);
  writeFileSync(path, bytes);
  return path;
}

function parts(jws: string): { header: string; signature: string } {
  const [header = '', , signature = ''] = jws.trim().split('.');
  return { header, signature };
}

function headerOf(jws: string): unknown {
  return JSON.parse(Buffer.from(parts(jws).header, 'base64url').toString());
}

function header(kid: string): unknown {
  return { alg: 'ES256', kid, 'qordia.url': TRADING, crit: ['qordia.url'] };
}

/** Whether another implementation of JOSE finds `jws` a signature of `manifest` by `jwk`. */
async function verifies(jws: string, manifest: Uint8Array, jwk: string): Promise<boolean> {
  const key = await importJWK(JSON.parse(jwk) as JWK, 'ES256');
  const { header: encoded, signature } = parts(jws);
  const payload = Buffer.from(manifest).toString('base64url');
  const options = { algorithms: ['ES256'], crit: { 'qordia.url': true } };
  return flattenedVerify({ protected: encoded, payload, signature }, key, options).then(
    () => true,
    () => false,
  );
}

describe('signed desks', () => {
  it('writes a new key, never over another, and prints only its public part', async () => {
    const path = join(folder, 'new.pem');
    const jwk = JSON.parse(writeKey(path)) as Record<string, string>;
    expect(Object.keys(jwk).sort()).toEqual(['crv', 'kid', 'kty', 'x', 'y']);
    expect([jwk['kty'], jwk['crv']]).toEqual(['EC', 'P-256']);
    for (const coordinate of [jwk['x'], jwk['y']]) {
      expect(Buffer.from(coordinate ?? '', 'base64url')).toHaveLength(32);
    }
    expect(jwk['kid']).toEqual(await calculateJwkThumbprint(jwk as JWK));
    const pem = readFileSync(path);
    expect(() => writeKey(path)).toThrow('exists already');
    expect(readFileSync(path)).toEqual(pem);
  });

  it('signs the bytes of a manifest for a place, naming the key keygen printed', async () => {
    const key = join(folder, 'signing.pem');
    const jwk = writeKey(key);
    const manifest = file('qordia.json', MANIFEST);
    const written = signDesk(key, TRADING, manifest);
    expect(written).toEqual(`${manifest}.jws`);
    const jws = readFileSync(written, 'utf8');
    expect(jws).toMatch(/^[\w-]+\.\.[\w-]{86}\n$/);
    expect(headerOf(jws)).toEqual(header((JSON.parse(jwk) as { kid: string }).kid));
    expect(await verifies(jws, MANIFEST, jwk)).toBe(true);
    expect(await verifies(jws, Buffer.from(`${MANIFEST.toString()} `), jwk)).toBe(false);
    expect(await verifies(jws, MANIFEST, writeKey(join(folder, 'other.pem')))).toBe(false);
  });

  it('signs only with P-256 private keys', () => {
    const pem = (key: KeyObject): string => key.export({ type: 'pkcs8', format: 'pem' }).toString();
    const p256 = generateKeyPairSync('ec', { namedCurve: 'P-256' }).privateKey;
    const others = [
      pem(generateKeyPairSync('ec', { namedCurve: 'P-384' }).privateKey),
      pem(generateKeyPairSync('ed25519').privateKey),
      createPublicKey(p256).export({ type: 'spki', format: 'pem' }).toString(),
      'not a key',
    ];
    const manifest = file('refused.json', MANIFEST);
    for (const [n, other] of others.entries()) {
      const key = file(`other-${String(n)}.pem`, other);
      expect(() => signDesk(key, TRADING, manifest)).toThrow('not a P-256 private key in PEM');
    }
  });
});

describe('places', () => {
  it('are the places the runtime reads, for the manifest signed', () => {
    const places = JSON.parse(readFileSync(new URL('places.json', FIXTURES), 'utf8')) as {
      allowed: string[];
      refused: string[];
    };
    for (const place of places.allowed) {
      expect(checkPlace(place, 'qordia.json')).toEqual(place);
    }
    const credentials = 'https://ci:secret@desks.acme.example/trading/';
    for (const place of [...places.refused, credentials]) {
      expect(() => checkPlace(place, 'qordia.json')).toThrow('is not an https URL');
    }
    expect(checkPlace('https://Desks.Acme.example', 'qordia.json')).toEqual(
      'https://desks.acme.example/',
    );
    for (const place of [TRADING.slice(0, -1), `${TRADING}other.json`]) {
      expect(() => checkPlace(place, 'qordia.json')).toThrow('nor the URL of qordia.json');
    }
  });
});

describe('signatures made by the qordia command', () => {
  // The key that made them was thrown away.
  const read = (name: string): Buffer => readFileSync(new URL(`node-signed/${name}`, FIXTURES));
  const jwk = read('key.jwk').toString().trim();
  const kid = (JSON.parse(jwk) as { kid: string }).kid;

  it.each([
    ['low-s.jws', false],
    ['high-s.jws', true],
  ])('%s is a signature as this code makes them', async (name, high) => {
    const jws = read(name).toString();
    expect(headerOf(jws)).toEqual(header(kid));
    expect(await verifies(jws, read('qordia.json'), jwk)).toBe(true);
    const s = Buffer.from(parts(jws).signature, 'base64url').subarray(32);
    expect(BigInt(`0x${s.toString('hex')}`) > ORDER / 2n).toBe(high);
  });
});
