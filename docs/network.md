# The network

A desk works on a bank's network as it comes: a proxy that inspects TLS with the bank's own CA,
servers that want a client certificate, and the certificates IT puts on its computers. Nothing in
the desk's manifest sets this up. The runtime follows the computer, and machine policy adds what
the computer does not say. ADR 0012 records the design.

Two things reach the network in a desk, and they follow different rules:
- **The runtime's own requests:** the desk's manifest, its modules and icon, sign-in and the
  state service. Machine policy applies to them.
- **The desk's pages:** each app and module runs in a webview (WebView2 on Windows), which has its
  own network stack. It follows the computer's settings, and machine policy does not reach it.

## Certificates the desk trusts

The runtime asks the operating system whether a server's certificate is valid, as the webviews do.
So a CA that IT installs in the computer's trusted roots, as for a proxy that inspects TLS, works
for both, with nothing else to set.

To trust a CA in the runtime's requests only, put it in the machine policy `CustomCAs`, as the
base64 of its DER: the body of a PEM file, on one line. Pages do not see it, so a CA that pages need
must go in the computer's store. An entry that is not a certificate is reported with the policy's
other problems, and one that the operating system refuses is logged. Either is left out.

On Windows, the runtime checks whether a server's certificate is revoked. When that cannot be
known, as when the revocation servers cannot be reached, it accepts the certificate. The first
connection to a server can wait up to 10 s for that answer, until Windows has it cached.

The runtime's requests use TLS 1.2 or 1.3 through rustls, not Windows' own TLS. So Windows' TLS
settings, such as its cipher order and its FIPS policy, do not apply to them.

## Client certificates

A server may ask for a client certificate, as a state service behind a bank's gateway does. The
runtime presents one only when the machine policy `ClientCertificateIssuers` names the CAs it may
come from, each by a part of the issuer's name, such as `Acme Issuing CA`.

When a server asks, the runtime looks in the user's personal store (`Cert:\CurrentUser\My`) for a
certificate:
- from one of those issuers;
- valid now;
- with its private key;
- that is not a CA's;
- whose key may sign, when it says what the key is for;
- that allows client authentication, or names no usage.

Of those, it presents the one that expires last. The key signs in Windows' key store, so a key
that cannot be exported works, such as one IT enrolled with a non-exportable key or in a TPM. A
key that asks the user for a PIN, as a smart card does, is not used yet.

Windows only for now. On macOS, client certificates from the Keychain come with M9.

This is for the runtime's own requests. A server that asks a page for a client certificate gets
the webview's own answer, which may be a dialog for the user to pick one.
