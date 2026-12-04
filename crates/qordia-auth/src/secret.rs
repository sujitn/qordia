//! Tokens that print nothing and leave memory when dropped. They have no `Serialize`, so they
//! cannot go into an event or a log line by accident.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use secrecy::{ExposeSecret, SecretString};
use sha2::{Digest, Sha256};

/// An access token: what apps call services with.
#[derive(Clone, Debug)]
pub struct AccessToken(SecretString);

impl AccessToken {
    /// A token the provider gave.
    #[must_use]
    pub fn new(token: String) -> Self {
        Self(token.into())
    }

    /// The token, for the app that asked for it.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }
}

/// A refresh token: what the desk gets access tokens with. No app ever sees one.
#[derive(Clone, Debug)]
pub struct RefreshToken(SecretString);

impl RefreshToken {
    /// A token the provider gave.
    #[must_use]
    pub fn new(token: String) -> Self {
        Self(token.into())
    }

    /// The token, for the provider and the secret store.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }
}

/// The SHA-256 of `text`, in base64url.
pub(crate) fn hash(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(text))
}
