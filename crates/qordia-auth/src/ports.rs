//! What signing in needs from the outside world.

use core::time::Duration;

use qordia_manifest::Auth;
use secrecy::SecretString;
use url::Url;

use crate::claims::Claims;
use crate::secret::{AccessToken, RefreshToken};

/// Names one request to the provider, so an answer that comes too late is known for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExchangeId(pub u64);

/// The `IdpClient` port: talks to the sign-in provider of `auth`. Both methods return at once.
pub trait IdpClient: Send + Sync {
    /// Sends `request`. Its one answer comes back later as a [`Report::Answered`] with `id`,
    /// within a minute.
    fn send(&self, id: ExchangeId, auth: &Auth, request: IdpRequest);

    /// Asks the provider to revoke `token`. Nothing comes back.
    fn revoke(&self, auth: &Auth, token: RefreshToken);
}

/// A request to the provider.
#[derive(Clone, Debug)]
pub enum IdpRequest {
    /// Find the page where users sign in.
    Discover,
    /// Swap the code a sign-in ended with for tokens.
    Redeem {
        /// The code.
        code: SecretString,
        /// The PKCE verifier.
        verifier: SecretString,
        /// The redirect address the code went to.
        redirect: Url,
    },
    /// Get an access token.
    Refresh {
        /// The refresh token.
        token: RefreshToken,
        /// What to ask for, separated by spaces.
        scopes: String,
    },
}

/// What the provider answered.
#[derive(Debug)]
pub enum IdpAnswer {
    /// To [`IdpRequest::Discover`]: the authorization endpoint.
    Discovered(Url),
    /// To [`IdpRequest::Redeem`].
    Redeemed {
        /// The claims of the ID token, whose signature is good.
        claims: Result<Box<Claims>, IdpError>,
        /// The refresh token, if it gave one.
        refresh: Option<RefreshToken>,
    },
    /// To [`IdpRequest::Refresh`].
    Refreshed {
        /// The access token.
        access: AccessToken,
        /// How long it lasts, if the provider says.
        lasts: Option<Duration>,
        /// The refresh token that replaces the one sent, if it does.
        refresh: Option<RefreshToken>,
    },
}

/// Why there is no answer.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IdpError {
    /// The refresh token or the code is no longer good, so the user must sign in again.
    #[error("the sign-in provider ended the session: {0}")]
    Ended(String),
    /// The provider refused this request.
    #[error("the sign-in provider refused: {0}")]
    Refused(String),
    /// The provider's answer is malformed or cannot be trusted.
    #[error("the sign-in provider's answer is not valid: {0}")]
    Invalid(String),
    /// The provider cannot be reached.
    #[error("the sign-in provider cannot be reached: {0}")]
    Unreachable(String),
}

/// Why a token is not good.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TokenError(pub String);

impl From<TokenError> for IdpError {
    fn from(error: TokenError) -> Self {
        Self::Invalid(error.0)
    }
}

/// What the adapters report back to the runtime.
#[derive(Debug)]
pub enum Report {
    /// The provider answered a request.
    Answered(ExchangeId, Result<IdpAnswer, IdpError>),
    /// The browser came back to the redirect address.
    Redirected(Url),
}

/// The `Browser` port: the user's own browser, and the way back from it.
pub trait Browser: Send + Sync {
    /// Listens on a loopback `redirect` address until [`Self::stop`], in place of any earlier one,
    /// and reports each visit as a [`Report::Redirected`]. Returns the address with the port it
    /// listens on.
    ///
    /// # Errors
    ///
    /// [`BrowserError`] when the port is taken.
    fn listen(&self, redirect: &Url) -> Result<Url, BrowserError>;

    /// Stops listening.
    fn stop(&self);

    /// Opens `page`.
    ///
    /// # Errors
    ///
    /// [`BrowserError`] when there is no browser to open it.
    fn open(&self, page: &Url) -> Result<(), BrowserError>;
}

/// Why the browser could not be used.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the browser cannot be used to sign in: {0}")]
pub struct BrowserError(pub String);

/// The `SecretStore` port: one secret per desk, kept between runs.
pub trait SecretStore: Send + Sync {
    /// The secret of `entry`, if there is one.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read.
    fn load(&self, entry: &str) -> Result<Option<SecretString>, StoreError>;

    /// Keeps `secret` in `entry`, in place of any there.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot take it.
    fn save(&self, entry: &str, secret: &SecretString) -> Result<(), StoreError>;

    /// Removes the secret of `entry`, if there is one.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be changed.
    fn clear(&self, entry: &str) -> Result<(), StoreError>;
}

/// Why the secret store failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the secret store failed: {0}")]
pub struct StoreError(pub String);

/// The `Presence` port.
pub trait Presence: Send + Sync {
    /// How long ago the user last touched the keyboard or mouse, in any program.
    fn idle_for(&self) -> Duration;
}

/// The `Entropy` port: randomness nobody can guess. Unlike `IdGen`, it never falls back to
/// anything weaker.
pub trait Entropy: Send + Sync {
    /// 32 random bytes.
    ///
    /// # Errors
    ///
    /// [`NoEntropy`] when the system has none to give.
    fn bytes(&self) -> Result<[u8; 32], NoEntropy>;
}

/// The system gives no randomness.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the system has no randomness to sign in with")]
pub struct NoEntropy;
