//! Recording fakes of the ports, for tests in any crate.
//!
//! Enable with `qordia-auth = { workspace = true, features = ["fakes"] }`.

use core::time::Duration;
use std::collections::BTreeMap;
use std::sync::Mutex;

use qordia_core::lock;
use qordia_manifest::Auth;
use secrecy::SecretString;
use url::Url;

use crate::ports::{
    Browser, BrowserError, Entropy, ExchangeId, IdpClient, IdpRequest, NoEntropy, Presence,
    SecretStore, StoreError,
};
use crate::secret::RefreshToken;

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
pub struct MemorySecrets(Mutex<BTreeMap<String, SecretString>>);

impl SecretStore for MemorySecrets {
    fn load(&self, entry: &str) -> Result<Option<SecretString>, StoreError> {
        Ok(lock(&self.0).get(entry).cloned())
    }

    fn save(&self, entry: &str, secret: &SecretString) -> Result<(), StoreError> {
        lock(&self.0).insert(entry.to_owned(), secret.clone());
        Ok(())
    }

    fn clear(&self, entry: &str) -> Result<(), StoreError> {
        lock(&self.0).remove(entry);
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
