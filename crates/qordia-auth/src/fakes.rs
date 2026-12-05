//! Recording fakes of the ports, for tests in any crate.
//!
//! Enable with `qordia-auth = { workspace = true, features = ["fakes"] }`.

use core::time::Duration;
use std::collections::BTreeMap;
use std::sync::Mutex;

use qordia_core::{Timestamp, lock};
use qordia_manifest::Auth;
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use url::Url;

use crate::attempt::field;
use crate::ports::{
    Browser, BrowserError, Entropy, ExchangeId, IdpAnswer, IdpClient, IdpError, IdpRequest,
    NoEntropy, Presence, Report, SecretStore, StoreError,
};
use crate::secret::{AccessToken, RefreshToken};

/// What comes back at once from a provider and a browser where `user` signs in and apps get every
/// token they ask for: the answers to what `idp` and `browser` were asked since the last call.
pub fn reports(
    auth: &Auth,
    user: &str,
    idp: &FakeIdp,
    browser: &FakeBrowser,
    now: Timestamp,
) -> Vec<Report> {
    let pages = browser.take().into_iter();
    let redirects = pages.map(|page| Report::Redirected(signed_in_on(&page)));
    let sent = idp.take().into_iter();
    let answers =
        sent.map(|(id, request)| Report::Answered(id, Ok(answer(auth, user, request, now))));
    redirects.chain(answers).collect()
}

/// Where `page` sends the user's browser back to. Its nonce serves as the code.
fn signed_in_on(page: &Url) -> Url {
    let field = |name| field(page, name).unwrap_or_default();
    let redirect = page.join(&field("redirect_uri"));
    let mut back = redirect.unwrap_or_else(|_| page.clone());
    back.query_pairs_mut()
        .append_pair("code", &field("nonce"))
        .append_pair("state", &field("state"));
    back
}

fn answer(auth: &Auth, user: &str, request: IdpRequest, now: Timestamp) -> IdpAnswer {
    match request {
        // No browser opens the page, so any will do.
        IdpRequest::Discover => IdpAnswer::Discovered(auth.redirect.clone()),
        IdpRequest::Redeem { code, .. } => {
            let claims = serde_json::from_value(id_token(auth, user, code.expose_secret(), now));
            IdpAnswer::Redeemed {
                claims: claims.map_err(|error| IdpError::Invalid(error.to_string())),
                refresh: Some(RefreshToken::new("refresh-token".to_owned())),
            }
        }
        IdpRequest::Refresh { scopes, .. } => IdpAnswer::Refreshed {
            access: AccessToken::new(format!("{user}'s token for {scopes}")),
            lasts: None,
            refresh: None,
        },
    }
}

/// The claims of an ID token for `user` at `now`, as JSON a test can change.
#[must_use]
pub fn id_token(auth: &Auth, user: &str, nonce: &str, now: Timestamp) -> Value {
    let seconds = now.as_millis() / 1000;
    json!({
        "iss": auth.issuer, "aud": auth.client_id, "nonce": nonce,
        "iat": seconds, "exp": seconds + 3600, "auth_time": seconds,
        "sub": user, "name": "Alice", "email": "alice@acme.example",
    })
}

/// Records what the provider is asked. Tests report its answers.
#[derive(Debug, Default)]
pub struct FakeIdp {
    sent: Mutex<Vec<(ExchangeId, IdpRequest)>>,
    revoked: Mutex<Vec<RefreshToken>>,
}

impl FakeIdp {
    /// The requests since the last call, oldest first.
    pub fn take(&self) -> Vec<(ExchangeId, IdpRequest)> {
        std::mem::take(&mut *lock(&self.sent))
    }

    /// The tokens revoked since the last call, oldest first.
    pub fn take_revoked(&self) -> Vec<RefreshToken> {
        std::mem::take(&mut *lock(&self.revoked))
    }
}

impl IdpClient for FakeIdp {
    fn send(&self, id: ExchangeId, _auth: &Auth, request: IdpRequest) {
        lock(&self.sent).push((id, request));
    }

    fn revoke(&self, _auth: &Auth, token: RefreshToken) {
        lock(&self.revoked).push(token);
    }
}

/// A browser that records the pages it opens, and listens on port 1.
#[derive(Debug, Default)]
pub struct FakeBrowser {
    opened: Mutex<Vec<Url>>,
    refuse: Mutex<bool>,
}

impl FakeBrowser {
    /// The pages opened since the last call, oldest first.
    pub fn take(&self) -> Vec<Url> {
        std::mem::take(&mut *lock(&self.opened))
    }

    /// Makes the browser refuse every later page.
    pub fn refuse(&self) {
        *lock(&self.refuse) = true;
    }
}

impl Browser for FakeBrowser {
    fn listen(&self, redirect: &Url) -> Result<Url, BrowserError> {
        let mut address = redirect.clone();
        match address.set_port(Some(1)) {
            Ok(()) => Ok(address),
            Err(()) => Err(BrowserError(format!("{redirect} takes no port"))),
        }
    }

    fn stop(&self) {}

    fn open(&self, page: &Url) -> Result<(), BrowserError> {
        if *lock(&self.refuse) {
            return Err(BrowserError("refused".to_owned()));
        }
        lock(&self.opened).push(page.clone());
        Ok(())
    }
}

/// Secrets in memory.
#[derive(Debug, Default)]
pub struct MemorySecrets {
    kept: Mutex<BTreeMap<String, SecretString>>,
    stuck: Mutex<bool>,
}

impl MemorySecrets {
    /// Makes the store refuse to remove anything, or lets it again.
    pub fn stick(&self, stuck: bool) {
        *lock(&self.stuck) = stuck;
    }
}

impl SecretStore for MemorySecrets {
    fn load(&self, entry: &str) -> Result<Option<SecretString>, StoreError> {
        Ok(lock(&self.kept).get(entry).cloned())
    }

    fn save(&self, entry: &str, secret: &SecretString) -> Result<(), StoreError> {
        lock(&self.kept).insert(entry.to_owned(), secret.clone());
        Ok(())
    }

    fn clear(&self, entry: &str) -> Result<(), StoreError> {
        if *lock(&self.stuck) {
            return Err(StoreError("stuck".to_owned()));
        }
        lock(&self.kept).remove(entry);
        Ok(())
    }
}

/// A user whose idle time tests set.
#[derive(Debug, Default)]
pub struct FakePresence(Mutex<Duration>);

impl FakePresence {
    /// Makes the user idle for `time`.
    pub fn set(&self, time: Duration) {
        *lock(&self.0) = time;
    }
}

impl Presence for FakePresence {
    fn idle_for(&self) -> Duration {
        *lock(&self.0)
    }
}

/// Predictable bytes: 1, then 2, and so on, or none once told.
#[derive(Debug, Default)]
pub struct FakeEntropy {
    next: Mutex<u8>,
    dry: Mutex<bool>,
}

impl FakeEntropy {
    /// Makes every later draw fail.
    pub fn dry_up(&self) {
        *lock(&self.dry) = true;
    }
}

impl Entropy for FakeEntropy {
    fn bytes(&self) -> Result<[u8; 32], NoEntropy> {
        if *lock(&self.dry) {
            return Err(NoEntropy);
        }
        let mut next = lock(&self.next);
        *next = next.wrapping_add(1);
        Ok([*next; 32])
    }
}
