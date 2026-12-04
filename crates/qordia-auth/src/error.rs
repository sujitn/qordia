//! The crate's one error type.

use qordia_core::{AppId, Classify, CoreError, ErrorCode, Scope};

use crate::ports::{BrowserError, IdpError, NoEntropy};

/// Why there is no token, or no sign-in.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// The desk is locked or signed out.
    #[error("nobody is signed in to the desk")]
    NotSignedIn,
    /// The app's manifest entry does not declare a scope it asked for.
    #[error("app `{app}` needs the `{scope}` scope in the desk's manifest")]
    Undeclared {
        /// The app.
        app: AppId,
        /// The scope.
        scope: Scope,
    },
    /// An app asked for a token good for nothing.
    #[error("ask for at least one scope")]
    NoScopes,
    /// A malformed scope, or a cap from `Limit`.
    #[error(transparent)]
    Core(#[from] CoreError),
    /// The provider gave none.
    #[error(transparent)]
    Provider(#[from] IdpError),
    /// The user cancelled the sign-in, or started another.
    #[error("the sign-in was cancelled")]
    Cancelled,
    /// The user did not finish the sign-in.
    #[error("the sign-in took too long")]
    TimedOut,
    /// Someone else tried to unlock the desk.
    #[error("another user locked this desk. Sign in as that user, or sign out first")]
    SomeoneElse,
    /// The browser could not be used.
    #[error(transparent)]
    Browser(#[from] BrowserError),
    /// The system gives no randomness.
    #[error(transparent)]
    NoEntropy(#[from] NoEntropy),
}

impl Classify for AuthError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::NotSignedIn | Self::SomeoneElse | Self::Provider(IdpError::Ended(_)) => {
                ErrorCode::Unauthenticated
            }
            Self::Undeclared { .. } | Self::Provider(IdpError::Refused(_)) => {
                ErrorCode::PermissionDenied
            }
            Self::NoScopes => ErrorCode::InvalidInput,
            Self::Core(error) => error.code(),
            Self::TimedOut => ErrorCode::Timeout,
            Self::Provider(IdpError::Invalid(_)) => ErrorCode::Internal,
            Self::Provider(IdpError::Unreachable(_))
            | Self::Cancelled
            | Self::Browser(_)
            | Self::NoEntropy(_) => ErrorCode::Unavailable,
        }
    }
}
