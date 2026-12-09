// Certificates for `pnpm test:network`, made fresh for each run in the user's personal store: a CA,
// a server certificate for 127.0.0.1 and `state.qordia.test` that it signs, and a client
// certificate it signs whose key cannot be exported, as from a TPM. The CA's, with its key, expires
// last, so a desk that took any certificate of the issuer would take it. Where the logon cannot
// hold a key in the user's store, as on the CI runner, the CA and the server's are made in the
// computer's store instead, and there is no client certificate. Windows only.
import { X509Certificate, randomBytes } from 'node:crypto';
import { readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';

import { powershell } from '../runtime/launch.mjs';

/**
 * The certificates, with the server's key in a PKCS#12 file for Node, and what removes them.
 * `clientName` is missing where there is no client certificate.
 * @typedef {{
 *   caName: string,
 *   caDer: string,
 *   caPem: string,
 *   clientName: string | undefined,
 *   pfx: Buffer,
 *   passphrase: string,
 *   remove: () => void,
 * }} Certificates
 */

const USER = 'Cert:\\CurrentUser\\My';
const COMPUTER = 'Cert:\\LocalMachine\\My';
/** What Windows says when the logon cannot make a key in the user's store (`NTE_PERM`). */
const NO_USER_KEYS = '0x80090010';

/** The PowerShell that makes them, with `@STORE@`, `@CLIENT@`, `@TAG@`, `@PFX@` and `@PASS@`. */
const MAKE = `$ErrorActionPreference = 'Stop'
$store = '@STORE@'
$until = (Get-Date).AddDays(1)
$ca = New-SelfSignedCertificate -Subject 'CN=Qordia Test CA @TAG@' -CertStoreLocation $store -KeyAlgorithm ECDSA_nistP256 -KeyUsage CertSign, CRLSign, DigitalSignature -TextExtension @('2.5.29.19={critical}{text}ca=1&pathlength=0') -KeyExportPolicy NonExportable -NotAfter $until.AddDays(1)
$server = New-SelfSignedCertificate -Subject 'CN=127.0.0.1' -Signer $ca -CertStoreLocation $store -KeyAlgorithm ECDSA_nistP256 -TextExtension @('2.5.29.17={text}IPAddress=127.0.0.1&DNS=state.qordia.test', '2.5.29.37={text}1.3.6.1.5.5.7.3.1') -KeyExportPolicy Exportable -NotAfter $until
$client = @CLIENT@
$pass = ConvertTo-SecureString -String '@PASS@' -Force -AsPlainText
$null = Export-PfxCertificate -Cert $server -FilePath '@PFX@' -Password $pass
Remove-Item -Path "$store\\$($server.Thumbprint)" -DeleteKey
@{ ca = [Convert]::ToBase64String($ca.RawData); thumbprints = @(@($ca.Thumbprint, $client.Thumbprint) -ne $null) } | ConvertTo-Json -Compress
`;
const CLIENT = `New-SelfSignedCertificate -Subject 'CN=Qordia Test User @TAG@' -Signer $ca -CertStoreLocation $store -KeyAlgorithm ECDSA_nistP256 -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.2') -KeyExportPolicy NonExportable -NotAfter $until`;

/**
 * Makes the certificates, with the server's PKCS#12 file in `dir`: in the user's store, or in the
 * computer's, without a client certificate, if the logon cannot hold a key in the user's.
 * @param {string} dir
 * @returns {Certificates}
 */
export function makeCertificates(dir) {
  try {
    return make(dir, USER);
  } catch (error) {
    const { stderr } = /** @type {{ stderr?: unknown }} */ (error);
    if (!String(stderr).includes(NO_USER_KEYS)) throw error;
    return make(dir, COMPUTER);
  }
}

/**
 * Makes the certificates in `store`, with a client certificate if it is the user's.
 * @param {string} dir
 * @param {string} store
 * @returns {Certificates}
 */
function make(dir, store) {
  const tag = randomBytes(6).toString('hex');
  const passphrase = randomBytes(16).toString('hex');
  const file = join(dir, 'server.pfx');
  const script = MAKE.replace('@CLIENT@', store === USER ? CLIENT : '$null')
    .replace('@STORE@', store)
    .replaceAll('@TAG@', tag)
    .replace('@PFX@', file.replaceAll("'", "''"))
    .replace('@PASS@', passphrase);
  /** @type {unknown} */
  const made = JSON.parse(powershell(script));
  const { ca, thumbprints } = /** @type {{ ca: string, thumbprints: string[] }} */ (made);
  const pfx = readFileSync(file);
  rmSync(file);
  return {
    caName: `Qordia Test CA ${tag}`,
    caDer: ca,
    caPem: new X509Certificate(Buffer.from(ca, 'base64')).toString(),
    clientName: store === USER ? `Qordia Test User ${tag}` : undefined,
    pfx,
    passphrase,
    remove: () => {
      const paths = thumbprints.map((t) => `'${store}\\${t}'`).join(', ');
      powershell(`Remove-Item -Path ${paths} -DeleteKey -ErrorAction SilentlyContinue`);
    },
  };
}
