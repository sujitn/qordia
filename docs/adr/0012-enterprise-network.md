# 0012: The enterprise network: one HTTP client, the OS's certificates and proxies

- Status: accepted
- Date: 2026-12-09
- Milestone: E3
- Changes: ADR 0010 (WinHTTP and SSPI calls in `qordia-sys-windows`), ADR 0011 (settings that grant)

## Context

A bank's desktop reaches the internet through a proxy that inspects TLS with the bank's own CA.
The proxy asks for the user's Windows sign-in (NTLM or Kerberos), and Windows finds it through a
PAC file or WPAD. Some servers want a client certificate, often from a key that cannot leave the
TPM or a smart card. Before E3 the runtime used reqwest with native-tls and reqwest's system
proxy. That read the proxy environment variables and the fixed proxy in Windows' settings, but no
PAC file, no WPAD and no proxy sign-in, and it took a client certificate only as bytes, so not
from a key that cannot be exported. Each adapter could also have made a client of its own.

## Decision

### One builder

`Network`, in `qordia-adapter-http`, makes every HTTP client of the runtime: the manifest, module
and icon fetches, the identity provider and the state service. `cargo xtask check` fails a crate
other than `qordia-adapter-http` with a normal dependency on an HTTP client library. Clippy's
`disallowed-methods` fails a reqwest client made anywhere but in `Network`. A test that needs a
plain client, such as one standing in for the user's browser, says why with `#[expect]`. The
updater (M9) and E4's HTTP sinks take a `Network` too.

### TLS

reqwest runs on rustls with the aws-lc-rs provider, preferring post-quantum key exchange. This is
reqwest's own default; rustls 0.23.48 deprecates ring's provider, which has neither. The OS checks
the server's certificate (`rustls-platform-verifier`), so a CA that IT installs in the OS store is
trusted, as the webviews trust it. On Windows, the verifier checks revocation of the end
certificate only. It accepts the certificate when revocation is unknown or the list is offline,
and refuses it when the certificate is revoked. The machine policy `CustomCAs` adds roots for the
runtime's own requests; webviews need the CA in the OS store.

The runtime's own requests no longer use Schannel. So Windows' TLS settings, such as its cipher
order, its TLS versions and its FIPS policy, do not apply to them: they use TLS 1.2 and 1.3 with
rustls's defaults. The webviews keep their own TLS stack (Chromium's in WebView2). The state
server keeps native-tls for Postgres only.

### Client certificates

On Windows, the runtime takes a client certificate from the user's personal store and signs with
its key in CNG (`rustls-cng`). So non-exportable and TPM keys work, and the key never enters the
process. A key that asks the user for a PIN, as a smart card does, is not used yet. When a server
asks, the runtime picks a certificate that is valid now, has a private key, is not a CA's, may
sign if its key usage is given, and either allows client authentication or has no extended key
usage. Its issuer's name must also contain one of the machine policy's
`ClientCertificateIssuers`. Of those that qualify, the one that expires last is used. When the
setting is unset, the runtime never presents a certificate. macOS (the Keychain) comes with M9.

### Proxies

For each https URL, the runtime uses the proxy the OS would use:

1. The `HTTPS_PROXY` (or `ALL_PROXY`) and `NO_PROXY` environment variables, as curl reads them,
   when set, for developers and CI. `NO_PROXY` alone also applies before the system's settings.
2. Windows: WinHTTP with the user's settings: the PAC file, perhaps found by WPAD, and failing
   that, the fixed proxy and its bypass list. Lookups run off the async threads, one at a time.
   A request waits 5 s at most for one, and then uses the fixed proxy; the answer, when it comes
   (WinHTTP has 30 s to fetch the PAC file), is kept for the next. An answer is kept per server
   for 5 minutes. When WPAD finds no PAC file, every server uses the fixed proxy for 5 minutes, so
   that a desk on a network without WPAD does not wait for it server by server; when the PAC file
   fails otherwise, for 30 s. The PAC file is asked about `https://host/`, without the default
   port, as browsers ask.
3. macOS: the proxies in System Settings, as reqwest reads them. PAC and WPAD come with M9.
4. Elsewhere: the variables only.

On Windows the runtime's tunnel, below, finds these proxies. Elsewhere reqwest finds them, and
signs in with Basic only, from the proxy's URL.

WinHTTP leaves out a `DIRECT` that follows proxies in a PAC answer (`PROXY a; PROXY b; DIRECT`
gives `a;b`), and reads a SOCKS proxy as direct. So the runtime tries the proxies in turn, and
never falls back to direct after them. The tunnel speaks plain HTTP to proxies, so it leaves out a
proxy reached over TLS (`HTTPS h:443`). A fixed proxy given per scheme with none for https means
direct, as in Windows, but a list of only proxies the tunnel cannot use gives no way at all.

On Windows, loopback is always direct; elsewhere, as `NO_PROXY` says, as curl has it. The desk has
no proxy setting of its own. Microsoft says WebView2's
proxy switches are not for production, so pages can only follow Windows' settings, and a proxy
for the runtime alone would split the desk.

### The tunnel

reqwest sends a fixed `Proxy-Authorization` and keeps its connections private, so it cannot answer
a proxy's 407 with Negotiate or NTLM, which take several legs on one connection. So on Windows the
runtime's clients send every https request through a proxy on loopback inside the runtime, which
runs on threads of its own until the last client is dropped. Clients give it a 256-bit secret made
for each run, so other programs on the computer cannot use it. For each CONNECT it:

- finds the proxies for the server, as above;
- answers a 407 itself. For Negotiate (Kerberos, or NTLM inside SPNEGO off a domain) or NTLM it
  uses SSPI as the logged-on user, so no password is kept, and when the proxy refuses Negotiate,
  it tries NTLM if the proxy offers it, as browsers do. It sends Basic only with credentials
  written in the proxy's URL, with the first request. It reads past the body of a 407, by its
  length or its chunks, so that a sign-in keeps its connection;
- tries the next proxy when one fails;
- connects to a server or proxy by its name with the dialer `Network` shares with syslog's audit
  records: to each address in turn, the next one 250 ms later while none has answered, as
  RFC 8305 has it, with 10 s in all. Windows takes 2 seconds to say that `::1` refused, so a
  proxy on `localhost` that listens on 127.0.0.1 alone would otherwise cost that on every
  connection;
- then copies bytes both ways, so TLS stays end to end and the tunnel never sees plain text.

A connection it cannot open fails with a 502, which each adapter reports as its own "cannot be
reached" error, so a sign-in reads it as the provider out of reach. It takes only CONNECT, as the
desk uses plain `http` only to loopback, which goes direct. Its caps are in `limits.rs`: tunnels
at once (past them a connection is closed, and the desk logs it), bytes of a head and of a 407's
body, proxies tried, requests to one proxy (five: Negotiate refused, then NTLM), bypass entries,
servers kept and requests waiting on a lookup (past them, a request uses the fixed proxy). A
client has 10 s to say where to, and opening a connection, sign-in included, has 30 s.

### Native calls

WinHTTP's proxy lookup and SSPI's Negotiate are system calls no safe crate wraps. They go in
`qordia-sys-windows` under ADR 0010's rules, as `proxy_settings`, `pac_answer` and `Negotiate`,
which hand back what Windows writes. The adapter reads those strings, so the unsafe code stays
small. Kerberos needs a domain, so it is tested by hand. Kerberos proxy sign-in on macOS
(GSS-API) comes with M9.

### Settings that grant

`CustomCAs` and `ClientCertificateIssuers` grant trust, where every earlier setting restricts.
Under ADR 0011's rule, "every level must allow", a user could add a CA of their own. So these two
are read from the machine level only. A user-level value is logged and ignored, and the ADMX
offers them under Computer Configuration only. Unset, they grant nothing. `OfflineGraceMinutes`
restricts, as the others do: the smallest value wins, and a value that cannot be read counts
as 0.

### Offline grace

The broker keeps, with the session, when the provider last confirmed it: at sign-in or a refresh.
A kept session that the provider last confirmed longer ago than the grace does not start: the
user signs in again, whether or not the provider answers now. A running desk ends the session
once the grace is over and its requests to the provider have then failed for a minute, the last
being its own check of the session. A request fails when the provider cannot be reached or sends
what no provider sends, as a captive portal's page; a provider that refuses or ends a token has
answered. So a running desk that reaches its provider never locks for this, whatever the value,
even 0, and nor does one whose proxy has a moment's trouble. A desk that wakes asks the provider
at once, and its network gets a minute to come up: an outage from before the sleep counts no
more. A restart does not lengthen the grace, as the time is kept.

The desk asks the provider about the session 5 minutes before the grace is over, so that a desk
in touch with it may be down that long, as for a restart. It asks no more often than every 5
minutes, so that a fleet of desks does not load the provider, and at least every 25. After a
failure it asks again a minute later, then at gaps that double up to 5 minutes, as the grace
ends, and a minute after that. So at 0 every restart asks the user to sign in, and under 10 a
restart may. A session lasts a minute past the grace without the provider, or 6 minutes for a
grace under 5. Until it ends the session stays `active`, and apps get the tokens they already
have. Then it expires: apps see `expired`, as for a session at its longest, and the IPC API gets
no new state. Setting the clock back lengthens the grace, as it does `maxMinutes`.

## Consequences

- A desk works behind an inspecting, authenticating proxy found by PAC or WPAD, with nothing to
  set up in the desk.
- The runtime's TLS no longer follows Windows' Schannel settings. A bank that needs FIPS 140-3
  for the runtime's own requests needs aws-lc-rs's FIPS build, which is not offered yet.
- On Windows, the first connection to a host can wait for the certificate's revocation status, at
  most 10 s, on the thread that makes it. Schannel used only what Windows had cached. The wait is
  longest where the revocation servers cannot be reached, and gone once Windows caches the
  answer or the server staples it.
- The runtime's hello carries a post-quantum key share, as Chrome's and Edge's have since 2024, so
  it is over 1 KB. A middlebox that cannot take a hello that large breaks the webviews as well.
  There is no switch to turn it off yet.
- The runtime holds a proxy on loopback. Only the runtime knows its secret.
- On macOS, PAC, WPAD, Kerberos proxy sign-in and client certificates wait for M9. Until then,
  macOS uses the fixed proxy in System Settings, with Basic only from `HTTPS_PROXY`, and a proxy
  that asks for Negotiate reads as out of reach.
- Kerberos itself, TPM and smart-card keys, and integrated sign-in on premises need a domain or
  hardware, so they are tested by hand, not in CI.
