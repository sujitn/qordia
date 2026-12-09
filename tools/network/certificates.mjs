// Certificates for `pnpm test:network`, made fresh for each run in the user's personal store: a CA,
// a server certificate for 127.0.0.1 and `state.qordia.test` that it signs, and a client
// certificate it signs whose key cannot be exported, as from a TPM. The CA's, with its key, expires
// last, so a desk that took any certificate of the issuer would take it. Windows only.
import { X509Certificate, randomBytes } from 'node:crypto';
import { readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';

import { powershell } from '../runtime/launch.mjs';

/**
 * The certificates, with the server's key in a PKCS#12 file for Node, and what removes them.
 * @typedef {{
 *   caName: string,
 *   caDer: string,
 *   caPem: string,
 *   clientName: string,
 *   pfx: Buffer,
 *   passphrase: string,
 *   remove: () => void,
 * }} Certificates
 */

/** The PowerShell that makes them, with `@TAG@`, `@PFX@` and `@PASS@` to fill in. */
const MAKE = `$ErrorActionPreference = 'Stop'
$store = 'Cert:\\CurrentUser\\My'
$until = (Get-Date).AddDays(1)
$ca = New-SelfSignedCertificate -Subject 'CN=Qordia Test CA @TAG@' -CertStoreLocation $store -KeyAlgorithm ECDSA_nistP256 -KeyUsage CertSign, CRLSign, DigitalSignature -TextExtension @('2.5.29.19={critical}{text}ca=1&pathlength=0') -KeyExportPolicy NonExportable -NotAfter $until.AddDays(1)
$server = New-SelfSignedCertificate -Subject 'CN=127.0.0.1' -Signer $ca -CertStoreLocation $store -KeyAlgorithm ECDSA_nistP256 -TextExtension @('2.5.29.17={text}IPAddress=127.0.0.1&DNS=state.qordia.test', '2.5.29.37={text}1.3.6.1.5.5.7.3.1') -KeyExportPolicy Exportable -NotAfter $until
$client = New-SelfSignedCertificate -Subject 'CN=Qordia Test User @TAG@' -Signer $ca -CertStoreLocation $store -KeyAlgorithm ECDSA_nistP256 -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.2') -KeyExportPolicy NonExportable -NotAfter $until
$pass = ConvertTo-SecureString -String '@PASS@' -Force -AsPlainText
$null = Export-PfxCertificate -Cert $server -FilePath '@PFX@' -Password $pass
Remove-Item "$store\\$($server.Thumbprint)"
@{ ca = [Convert]::ToBase64String($ca.RawData); thumbprints = @($ca.Thumbprint, $client.Thumbprint) } | ConvertTo-Json -Compress
`;

/**
 * Makes the certificates, with the server's PKCS#12 file in `dir`.
 * @param {string} dir
 * @returns {Certificates}
 */
export function makeCertificates(dir) {
  const tag = randomBytes(6).toString('hex');
  const passphrase = randomBytes(16).toString('hex');
  const file = join(dir, 'server.pfx');
  const script = MAKE.replaceAll('@TAG@', tag)
    .replaceAll('@PFX@', file.replaceAll("'", "''"))
    .replaceAll('@PASS@', passphrase);
  /** @type {unknown} */
  const made = JSON.parse(powershell(script));
  const { ca, thumbprints } = /** @type {{ ca: string, thumbprints: string[] }} */ (made);
  const pfx = readFileSync(file);
  rmSync(file);
  return {
    caName: `Qordia Test CA ${tag}`,
    caDer: ca,
    caPem: new X509Certificate(Buffer.from(ca, 'base64')).toString(),
    clientName: `Qordia Test User ${tag}`,
    pfx,
    passphrase,
    remove: () => {
      const paths = thumbprints.map((t) => `'Cert:\\CurrentUser\\My\\${t}'`).join(', ');
      powershell(`Remove-Item -ErrorAction SilentlyContinue ${paths}`);
    },
  };
}
