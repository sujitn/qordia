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

## Proxies

The runtime sends each request through the proxy the computer would use, and asks it for nothing
in the manifest:

1. **`HTTPS_PROXY` (or `ALL_PROXY`) and `NO_PROXY`**, when they are set, as curl reads them. These
   are for developers and CI, such as `HTTPS_PROXY=http://user:password@proxy:3128`. `NO_PROXY`
   set on its own sends the servers it lists direct, and the rest follow the computer's settings.
2. **Windows:** the user's proxy settings, as WinHTTP reads them: a PAC file, perhaps found by
   WPAD, or else the fixed proxy and its bypass list. Finding and running the PAC file has 5 s,
   after which that request uses the fixed proxy. The answer is kept for 5 minutes for each
   server. When WPAD finds no PAC file, the fixed proxy is used for every server for 5 minutes
   before the runtime looks again, and when the PAC file fails otherwise, for 30 s.
3. **macOS:** the proxies in System Settings. PAC files and WPAD come with M9.
4. **Linux:** the variables only.

On Windows, requests to the computer itself (`localhost`, `127.0.0.1` and `::1`) always go direct.
On macOS and Linux they go direct when `NO_PROXY` or the bypass list in System Settings names
them, so a developer who sets `HTTPS_PROXY` sets `NO_PROXY=localhost,127.0.0.1,::1` too.

On Windows, a proxy that asks the user to sign in gets the user's Windows sign-in, with Kerberos
or NTLM, as the browser's would. No password is asked for or kept. On every system, a proxy that
wants a password (Basic) gets the one written in `HTTPS_PROXY`, and is refused otherwise.

The runtime opens a tunnel through the proxy to each server, so TLS runs from the runtime to the
server, or to the proxy when it inspects TLS. It tries each proxy that a PAC file names in turn.
It does not then try going direct, even when the PAC file says `DIRECT` after the proxies, because
Windows leaves that out of its answer. It cannot use a SOCKS proxy, which Windows reports as none,
so requests go direct. Nor can it use a proxy reached over TLS (`HTTPS proxy:443`): when those
are all that a PAC file or the settings name, requests fail rather than go direct.

When no proxy lets a request through, the runtime reports the server as out of reach, as when the
network is down. The runtime's log says why each tunnel failed.

The runtime connects to each address of a server's name in turn, and tries the next one too when
the last has not answered in 250 ms, as browsers do. So a proxy on `localhost` that listens on
127.0.0.1 alone, or a server whose IPv6 address cannot be reached, costs a quarter of a second, not
the 2 seconds Windows takes to refuse `::1` or the 10 seconds it waits for an address that never
answers.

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

## Pages

Each app and module page runs in WebView2 on Windows, which has the network stack of Microsoft
Edge. Machine policy and `HTTPS_PROXY` do not reach it, and neither do Edge's own policies:
Microsoft says "Policies for Microsoft Edge don't apply to the WebView2 Runtime and WebView2 apps",
and WebView2's own policies say nothing of proxies, sign-in or CAs. So pages follow the computer:
- **Proxies:** the user's Windows proxy settings: the PAC file, WPAD or the fixed proxy. A proxy
  that asks for the Windows sign-in gets it, as in Edge. WebView2 has switches for a proxy of its
  own, but Microsoft says not to use its browser switches in production, so the desk sets none.
- **CAs:** Edge trusts the roots that IT installs in the computer's store, besides its own list.
  A CA for a proxy that inspects TLS must go there for pages; `CustomCAs` does not reach them.
- **Client certificates:** the page's server gets WebView2's own answer, as above.

On macOS, pages run in WKWebView, which follows System Settings and the Keychain. The desk is
tested on macOS with M9.

## Integrated sign-in

A desk signs the user in at the identity provider in the user's own browser, not in a webview. So
an on-premises provider, such as ADFS or Keycloak with Kerberos, signs a Windows user in without a
password where the browser allows it. In Edge and Chrome, that is the policy `AuthServerAllowlist`
with the provider's host, such as `login.corp.example`; Edge also allows the Local Intranet zone. The
runtime's own calls to the provider need no Kerberos. This needs an Active Directory domain, so
it is not tested yet.

Sources: [WebView2 and Edge policies](https://learn.microsoft.com/en-us/deployedge/webview2-enterprise),
[WebView2 policies](https://learn.microsoft.com/en-us/deployedge/microsoft-edge-webview-policies),
[WebView2 browser flags](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/webview-features-flags),
[Edge's certificate checks](https://learn.microsoft.com/en-us/deployedge/microsoft-edge-security-cert-verification).
