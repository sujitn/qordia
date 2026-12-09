# Sign-in and tokens

A desk whose manifest has an `auth` section signs its user in through an OpenID Connect provider
before any app opens. Apps then ask the runtime for access tokens. Only the runtime deals with the
provider, so apps hold no client id and no refresh token.

## What is kept where

| Secret | Where it lives | Who can read it |
|---|---|---|
| Refresh token | The runtime's memory, and the OS keyring between runs | The runtime |
| Access tokens | The runtime's memory | Apps, each for the scopes its manifest entry declares |
| Code, PKCE verifier, `state`, `nonce` | The runtime's memory, for one sign-in | The runtime |

`RefreshToken` has no `Serialize` and prints nothing, so it cannot go into an IPC answer, an event
or a log line. Its keyring entry is named by the desk id, the issuer and the client id. The desk id
of a manifest from the network includes its origin (ADR 0002), so another site's manifest never
reads it.

## Signing in

1. The runtime reads the provider's discovery document and opens the user's own browser, as
   RFC 8252 asks. No Qordia window ever shows a password field.
2. The provider sends the browser back with a code, to
   [`auth.redirectUri`](../manifest.md#sign-in). For a loopback address, the runtime listens there,
   on a free port unless it names one.
3. The runtime redeems the code, checks the ID token, and puts the refresh token in the keyring. If
   the ID token lacks the user's name, the provider's user-info endpoint may have it.

It asks for `openid`, `offline_access` and the desk's `auth.scopes`. Every access token comes from the
refresh token, asked for with the first two and exactly the scopes the app named.

A provider that gives no refresh token fails the sign-in. Some give one only to clients set up for it,
or after `prompt=consent`. The desk never sends that, because Entra ID then refuses users who may not
consent for themselves.

A `qordia://auth` link starts a second runtime process with no manifest. `state` is
`<desk id>.<random>`, split at its last dot, so that process knows which desk asked. It checks that
this looks like a desk id, hands the link to that desk through the single-instance plugin, and exits. If the desk is
not running, it says so and exits.

### What the user sees

The runtime's own sign-in page, which has "Sign in" when the desk is signed out, and "Sign in" or
"Sign out" when it is locked. While the browser is open, it has "Cancel". Cancelling, or ten
minutes without an answer, goes back to where it was. Clicking the tray icon or starting the desk
again brings the page to the front as it is. The tray gets "Sign out".

### Entra Conditional Access

A policy that requires a compliant or joined device checks the browser the desk opens. Microsoft
supports the system browser for it, but only one that can show the device: on Windows, Edge signed
in to the browser, Chrome with the policy `CloudAPAuthEnabled` or the Microsoft Single Sign On
extension, or Firefox with "Allow Windows single sign-on"; on macOS, Edge, Chrome with that
extension, Firefox or Safari, with the Enterprise SSO plug-in set up. A private window, blocked
cookies or any other default browser, such as Brave, is refused (`AADSTS53000`).

Whether the desk's own requests pass too, the code redemption and each refresh, which run without
the browser, Microsoft does not say. One manual run decides it, and it has not been done yet:

1. A tenant with Entra ID P1 and Intune, such as Intune's trial, and a Windows 11 VM joined to
   Entra ID and enrolled in Intune as a test user, with a compliance policy that shows it compliant.
2. The desk registered as in [sign-in](../manifest.md#sign-in), with one API scope, and a
   Conditional Access policy that is on, for that user and all resources, granting access only to a
   compliant device. The desk's manifest goes in a `*.local.json` file, which git ignores.
3. On the VM, with Edge signed in as the default browser: sign in, have an app get a token, wait
   more than an hour, and have it get one again. Repeat with `auth.session` set, so the sign-in asks
   for credentials.
4. Two controls, each refused: the same VM with Chrome as the default browser, without the setting
   above, and a device that is not compliant.

It passes when Entra ID's sign-in logs show Conditional Access "Success", with the device and
"Compliant: Yes", for the interactive sign-in and for the redemption and every refresh. If the
desk's own requests fail, the desk needs to sign in through the Windows account broker (WAM) and the
macOS Enterprise SSO plug-in instead.

## The session

| State | What it holds | What can happen next |
|---|---|---|
| Signed out | nothing | sign in; restore the stored session |
| Signing in | this sign-in's secrets, and who locked the desk, if anyone | signed in; given up; sign out |
| Active | the user, when they signed in, access tokens | refresh; lock; sign out |
| Refreshing | the same, with one refresh under way | done; lock; sign out |
| Locked: idle or expired | the user, and why | sign in again; sign out |

Each state is a type with only these moves, and a move uses the state up. So refreshing twice at
once, or from a locked desk, does not compile. Providers that rotate refresh tokens end the session
when one is used twice, so this is also what keeps users signed in.

- **Locked** hides every window but the sign-in page. Apps keep running but get no tokens, and
  nothing opens: not from the launcher module, not for an app that calls `fdc3.open` or raises an
  intent.
  Only the same user can unlock it; someone else signs out first. Locking deletes and revokes the
  refresh token, so restarting the runtime does not get round it.
- **Signed out** deletes and revokes the refresh token, tells every app, and closes every app window
  a second later. The next sign-in closes any that are left and opens the start workspace. If the
  keyring does not delete the token, the desk tries again until it quits.
- **An answer that comes too late**, after a lock or a sign-out, changes nothing, and a refresh
  token in it is revoked.
- **Only a refusal of the session locks the desk.** When the provider refuses a token for some API,
  perhaps because that one wants a second factor, the call fails, and the runtime at once asks for a
  token without app scopes. The desk locks if that is refused too.
- **Provider unreachable**: the session stays active and apps' calls fail with `unavailable`. A user
  with a stored session can start the desk during an outage.
- **A refresh at least every 25 minutes** notices a disabled account, and keeps a provider with an
  idle timeout from ending the session. While the provider is unreachable, the desk tries every
  minute.
- **A stored session** goes on only if it was signed in with the scopes the manifest has now.
- **A new refresh token is stored before the access token that came with it is given out.** If the
  keyring fails, the entry there is removed, as a token that was replaced may end the session, and
  the user signs in at the next start.

### Policy

- `auth.session.idleMinutes` locks the desk once the user has not touched the keyboard or mouse, in
  any program, for that long. Time asleep counts, so a computer that slept through the limit wakes
  locked.
- `auth.session.maxMinutes` locks it that long after sign-in.

With either one, every sign-in asks for credentials (`prompt=login`), so a browser that is still
signed in is not enough. Anyone at the desk can edit that out of the address, so the ID token must
also say that the user has just signed in (`auth_time`, which `max_age` asks for). With
`idleMinutes`, the desk also signs in at every start, because nothing says how long the user was away.

## Threats

| Threat | Answer | Test |
|---|---|---|
| An app asks for a scope it did not declare | `permission_denied`, before the provider hears of it | undeclared scopes |
| An app learns who the user is | `getUser` gives only what its declared `openid`, `profile` and `email` scopes cover | each scope |
| A page reads the refresh token | It never reaches a webview | below |
| Another program takes the code | PKCE (S256) | the mock refuses a wrong verifier |
| A web page completes a sign-in of its own | `state` must match the sign-in under way, once. Anything else is ignored, so it cannot end that sign-in either | wrong, missing and reused `state` |
| Guessable `state`, `nonce` or verifier | 256 random bits each. Without OS randomness the sign-in fails. `IdGen` is not used, since it falls back to a counter | randomness that fails |
| A forged or replayed ID token | Signature from the issuer's keys, with RS256, PS256 or ES256 only; exact `iss`, so Entra ID needs a tenant's own issuer, not `common`; `aud` and `azp`; `exp` and `iat` with 60 s of skew; `nonce`; a recent `auth_time`, when credentials were asked for | one bad token for each |
| A hostile discovery document | Its `issuer` must be the manifest's. Every endpoint must be https or loopback http, so it cannot make the runtime open a file or a program. No redirects | each endpoint |
| A hostile manifest signs the user in elsewhere | The runtime asks before it opens a desk from a link, naming its origin, and the browser shows the provider's address | M1's prompt |
| Oversized or endless answers | `Limit`s for the provider's answers (256 KiB), scopes per app (64), kept tokens (64) and waiting calls (64) | each limit |
| Tokens in logs | Every log line passes a filter that removes words longer than a UUID, and the values of `code` and `*token` fields | real log lines stay whole; tokens go |
| Someone uses an unattended desk | `idleMinutes` | a fake idle time |
| A leaver keeps working | A refused session locks the desk | the mock disables the user |

**The refresh token test.** `pnpm test:sign-in` runs the real runtime against the mock provider, which
lists every refresh token it issues. It signs in, gets tokens, refreshes, locks and signs out. Then it
looks for each refresh token in everything the runtime sent a page, in every log line down to `trace`,
and in what the app windows stored.

## What this does not protect against

- **Other programs of the same OS user.** They can read the keyring and the runtime's memory. The
  keyring entry stays on this computer, so it does not roam with a Windows profile.
- **A user who changes the clock** to outlast `idleMinutes` or `maxMinutes`. The provider's own limits
  still hold.
- **An app that keeps its access token** after a lock or sign-out. It works until it expires.
- **Apps' own cookies.** Sign-out closes windows but leaves what web apps stored for themselves.
- **The provider's session in the browser.** Sign-out ends the desk's session, not that one.
- **A provider that grants more than was asked.** If Entra ID puts every permission the user
  consented to for an API into its tokens, the boundary between apps there is the API, not the
  scope. To be checked against a real tenant.
