//! The user's sign-in, and the access tokens apps get from it. The session is a state machine
//! ([`Session`]), and [`Broker`] drives it: it takes one input at a time and returns what to do.
//!
//! Domain crate: pure Rust with no Tauri, no I/O and no async runtime. docs/security/auth.md says
//! what it protects and how.
#![forbid(unsafe_code)]

mod attempt;
mod broker;
mod claims;
mod error;
#[cfg(any(test, feature = "fakes"))]
pub mod fakes;
mod ports;
mod provider;
mod roles;
mod scopes;
mod secret;
mod session;
mod stored;
mod tokens;

pub use attempt::{Attempt, Secrets, desk_of};
pub use broker::{Action, Broker, Input};
pub use claims::{Bearer, Claims};
pub use error::AuthError;
pub use ports::{
    Browser, BrowserError, Entropy, ExchangeId, IdpAnswer, IdpClient, IdpError, IdpRequest,
    NoEntropy, Presence, Report, SecretStore, StoreError, TokenError, authorization,
    endpoint_entry, registry_entry,
};
pub use provider::Provider;
pub use roles::Missing;
pub use scopes::{AppScopes, check_scopes, state_scopes};
pub use secrecy::{ExposeSecret, SecretString};
pub use secret::{AccessToken, RefreshToken};
pub use session::{Active, Exchange, Live, Locked, Refreshing, Session, SignedOut, SigningIn, Why};
