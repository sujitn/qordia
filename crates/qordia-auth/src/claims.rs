//! The claims of an ID token: who signed in, for whom and when.

use core::time::Duration;

use qordia_core::Timestamp;
use qordia_manifest::Auth;
use qordia_types::User;
use serde::Deserialize;

use crate::attempt::{Attempt, wants_credentials};
use crate::ports::IdpError;

/// How far the provider's clock may be from this one.
const SKEW: Duration = Duration::from_secs(60);

/// The claims the desk reads.
#[derive(Clone, Debug, Deserialize)]
pub struct Claims {
    iss: String,
    sub: String,
    aud: Audience,
    azp: Option<String>,
    exp: u64,
    iat: u64,
    nonce: Option<String>,
    auth_time: Option<u64>,
    name: Option<String>,
    email: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

/// What the provider's user-info endpoint says.
#[derive(Deserialize)]
struct UserInfo {
    sub: String,
    name: Option<String>,
    email: Option<String>,
}

impl Claims {
    /// Whether the user's name is elsewhere: some providers keep it out of the ID token.
    #[must_use]
    pub const fn lack_name(&self) -> bool {
        self.name.is_none()
    }

    /// Takes the user's name and email address from `user_info`, if that is about the same user.
    pub fn complete(&mut self, user_info: &[u8]) {
        if let Ok(info) = serde_json::from_slice::<UserInfo>(user_info)
            && info.sub == self.sub
        {
            self.name = info.name;
            self.email = self.email.take().or(info.email);
        }
    }

    /// The user, if every claim is right for `attempt` at `now`. The adapter has checked the
    /// signature.
    pub(crate) fn user(
        self,
        auth: &Auth,
        attempt: &Attempt,
        now: Timestamp,
    ) -> Result<User, IdpError> {
        let client = &auth.client_id;
        // The user had to show credentials after this.
        let since = wants_credentials(auth).then_some(attempt.started);
        let seconds = |claim: u64| Timestamp::from_millis(claim.saturating_mul(1000));
        let for_us = match &self.aud {
            Audience::One(aud) => aud == client,
            Audience::Many(auds) => {
                auds.contains(client) && (auds.len() == 1 || self.azp.is_some())
            }
        };
        let checks = [
            ("issuer", self.iss == auth.issuer),
            ("audience", for_us),
            (
                "authorized party",
                self.azp.as_ref().is_none_or(|azp| azp == client),
            ),
            (
                "nonce",
                self.nonce.as_deref() == Some(attempt.secrets.nonce.as_str()),
            ),
            ("expiry", now.saturating_since(seconds(self.exp)) < SKEW),
            (
                "issue time",
                seconds(self.iat).saturating_since(now) <= SKEW,
            ),
            (
                "sign-in time",
                since.is_none_or(|since| {
                    let at = self.auth_time.map(seconds);
                    at.is_some_and(|at| since.saturating_since(at) <= SKEW)
                }),
            ),
        ];
        if let Some((claim, _)) = checks.iter().find(|(_, good)| !good) {
            return Err(IdpError::Invalid(format!(
                "the ID token has the wrong {claim}"
            )));
        }
        Ok(User {
            id: self.sub,
            name: self.name,
            email: self.email,
        })
    }
}
