//! The states of the user's session. Each is a type, its methods are the only ways out of it, and
//! each uses it up. So a move the state does not have does not compile, and no move happens twice:
//!
//! ```
//! # use qordia_auth::{Active, Exchange, Refreshing};
//! fn refresh(desk: Active, exchange: Exchange) -> Refreshing {
//!     desk.refresh(exchange)
//! }
//! ```
//!
//! A locked desk cannot refresh:
//!
//! ```compile_fail
//! # use qordia_auth::{Exchange, Locked, Refreshing};
//! fn refresh(desk: Locked, exchange: Exchange) -> Refreshing {
//!     desk.refresh(exchange)
//! }
//! ```
//!
//! nor a refreshing desk refresh again, which would use its refresh token twice:
//!
//! ```compile_fail
//! # use qordia_auth::{Exchange, Refreshing};
//! fn refresh(desk: Refreshing, exchange: Exchange) -> Refreshing {
//!     desk.refresh(exchange)
//! }
//! ```
//!
//! nor a desk refresh after a sign-out:
//!
//! ```compile_fail
//! # use qordia_auth::{Active, Exchange};
//! fn refresh(desk: Active, exchange: Exchange) {
//!     desk.sign_out();
//!     desk.refresh(exchange);
//! }
//! ```
//!
//! nor a locked desk open without a sign-in:
//!
//! ```compile_fail
//! # use qordia_auth::{Active, Live, Locked};
//! fn unlock(desk: Locked, live: Live) -> Active {
//!     desk.signed_in(live)
//! }
//! ```

use std::collections::BTreeSet;

use qordia_core::Timestamp;
use qordia_types::User;
use qordia_types::session_v1::SessionState;

use crate::attempt::Attempt;
use crate::ports::ExchangeId;
use crate::roles::Missing;
use crate::scopes::AppScopes;
use crate::secret::RefreshToken;
use crate::tokens::Tokens;

/// The user's session on the desk.
#[derive(Debug)]
pub enum Session {
    /// Nobody is signed in.
    SignedOut(SignedOut),
    /// The user is signing in.
    SigningIn(SigningIn),
    /// The user is signed in.
    Active(Active),
    /// The user is signed in, and the desk has asked the provider for a token.
    Refreshing(Refreshing),
    /// The user must sign in again.
    Locked(Locked),
}

impl Session {
    /// The state as apps see it. Someone signing in changes nothing for them until it works.
    pub(crate) const fn state(&self) -> SessionState {
        match self {
            Self::Active(_) | Self::Refreshing(_) => SessionState::Active,
            Self::Locked(locked)
            | Self::SigningIn(SigningIn {
                from: Some(locked), ..
            }) => match locked.why {
                Why::Idle => SessionState::Locked,
                Why::Expired => SessionState::Expired,
            },
            Self::SignedOut(_) | Self::SigningIn(_) => SessionState::SignedOut,
        }
    }

    /// The session's user and tokens, while there are any.
    pub(crate) const fn live(&self) -> Option<&Live> {
        match self {
            Self::Active(active) | Self::Refreshing(Refreshing { active, .. }) => {
                Some(&active.live)
            }
            _ => None,
        }
    }

    pub(crate) fn live_mut(&mut self) -> Option<&mut Live> {
        match self {
            Self::Active(active) | Self::Refreshing(Refreshing { active, .. }) => {
                Some(&mut active.live)
            }
            _ => None,
        }
    }
}

/// Who is signed in, and their tokens. Only an active or refreshing session has one.
#[derive(Debug)]
pub struct Live {
    pub(crate) user: User,
    pub(crate) since: Timestamp,
    pub(crate) refresh: RefreshToken,
    /// A hash of how the desk signed the user in: the scopes it asked for, and how it grants
    /// roles. The secret store has little room.
    pub(crate) fingerprint: String,
    pub(crate) roles: BTreeSet<String>,
    /// Why the ID token granted no roles, at sign-in. A session of an earlier run never says.
    pub(crate) missing: Option<Missing>,
    pub(crate) tokens: Tokens,
    /// When the provider must next hear from the desk.
    pub(crate) due: Timestamp,
    /// When the provider last confirmed the session: at sign-in, or by a refresh.
    pub(crate) heard: Timestamp,
}

/// A request for an access token good for `scopes`.
#[derive(Debug)]
pub struct Exchange {
    pub(crate) id: ExchangeId,
    pub(crate) scopes: AppScopes,
    pub(crate) since: Timestamp,
}

/// Why the desk is locked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The user was idle for too long.
    Idle,
    /// The session reached its longest, or the provider ended it.
    Expired,
}

/// Nobody is signed in.
#[derive(Debug, Default)]
pub struct SignedOut(());

impl SignedOut {
    /// The user starts to sign in.
    #[must_use]
    pub fn sign_in(self, attempt: Attempt) -> SigningIn {
        SigningIn {
            attempt,
            from: None,
        }
    }

    /// The session of an earlier run goes on.
    #[must_use]
    pub fn restore(self, live: Live) -> Active {
        Active { live }
    }
}

/// The user is signing in, to a new session or to unlock the desk.
#[derive(Debug)]
pub struct SigningIn {
    pub(crate) attempt: Attempt,
    from: Option<Locked>,
}

impl SigningIn {
    /// The provider says who signed in. A locked desk opens only to the user who locked it.
    ///
    /// # Errors
    ///
    /// The desk, still locked, and someone else's refresh token, to be revoked.
    pub fn signed_in(self, live: Live) -> Result<Active, (Locked, RefreshToken)> {
        match self.from {
            Some(locked) if locked.user.id != live.user.id => Err((locked, live.refresh)),
            _ => Ok(Active { live }),
        }
    }

    /// Nobody signed in, so the session is what it was before.
    #[must_use]
    pub fn give_up(self) -> Session {
        self.from
            .map_or_else(|| Session::SignedOut(SignedOut(())), Session::Locked)
    }

    /// Signs out the user who locked the desk, if anyone did.
    #[must_use]
    pub fn sign_out(self) -> SignedOut {
        SignedOut(())
    }
}

/// The user is signed in.
#[derive(Debug)]
pub struct Active {
    pub(crate) live: Live,
}

impl Active {
    /// The desk asks the provider for a token.
    #[must_use]
    pub fn refresh(self, exchange: Exchange) -> Refreshing {
        Refreshing {
            active: self,
            exchange,
        }
    }

    /// The user must sign in again. Their tokens come back, to be revoked.
    #[must_use]
    pub fn lock(self, why: Why) -> (Locked, RefreshToken) {
        let Live { user, refresh, .. } = self.live;
        (Locked { user, why }, refresh)
    }

    /// Ends the session. Its tokens come back, to be revoked.
    #[must_use]
    pub fn sign_out(self) -> (SignedOut, RefreshToken) {
        (SignedOut(()), self.live.refresh)
    }
}

/// The user is signed in, and the desk has asked the provider for a token.
#[derive(Debug)]
pub struct Refreshing {
    active: Active,
    pub(crate) exchange: Exchange,
}

impl Refreshing {
    /// The provider has answered, or cannot.
    #[must_use]
    pub fn done(self) -> (Active, Exchange) {
        (self.active, self.exchange)
    }

    /// As [`Active::lock`]. The answer will come too late.
    #[must_use]
    pub fn lock(self, why: Why) -> (Locked, RefreshToken) {
        self.active.lock(why)
    }

    /// As [`Active::sign_out`]. The answer will come too late.
    #[must_use]
    pub fn sign_out(self) -> (SignedOut, RefreshToken) {
        self.active.sign_out()
    }
}

/// The user must sign in again.
#[derive(Debug)]
pub struct Locked {
    user: User,
    why: Why,
}

impl Locked {
    /// The user starts to sign in again.
    #[must_use]
    pub fn sign_in(self, attempt: Attempt) -> SigningIn {
        SigningIn {
            attempt,
            from: Some(self),
        }
    }

    /// Ends the session.
    #[must_use]
    pub fn sign_out(self) -> SignedOut {
        SignedOut(())
    }
}
