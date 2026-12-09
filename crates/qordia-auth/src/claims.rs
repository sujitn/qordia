//! The claims of a token: who signed in, for whom and when.

use core::slice;
use core::time::Duration;
use std::collections::BTreeSet;

use qordia_core::Timestamp;
use qordia_manifest::{Auth, Roles};
use qordia_types::User;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::attempt::{Attempt, wants_credentials};
use crate::ports::{IdpError, TokenError};
use crate::roles::{Missing, grant};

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
    /// The other claims, among them any that grants roles.
    #[serde(flatten)]
    rest: Map<String, Value>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn names(&self) -> &[String] {
        match self {
            Self::One(name) => slice::from_ref(name),
            Self::Many(names) => names,
        }
    }
}

/// What the provider's user-info endpoint says.
#[derive(Deserialize)]
struct UserInfo {
    sub: String,
    name: Option<String>,
    email: Option<String>,
}

/// Who sends an access token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bearer {
    /// The token's subject: the user's id at the provider.
    pub user: String,
    /// How much longer the token is good.
    pub lasts: Duration,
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

    /// The roles `roles` grants the user, from the claim it names: a list of values, or one.
    ///
    /// # Errors
    ///
    /// [`Missing`] when the token does not have the claim.
    pub fn granted(&self, roles: &Roles) -> Result<BTreeSet<String>, Missing> {
        let values = match self.rest.get(&roles.claim) {
            Some(Value::Array(values)) => values.iter().filter_map(Value::as_str).collect(),
            Some(Value::String(value)) => vec![value.as_str()],
            _ if self.points_elsewhere(&roles.claim) => return Err(Missing::Elsewhere),
            _ => return Err(Missing::Absent),
        };
        Ok(grant(&roles.grants, &values))
    }

    /// Whether the token says where to find `claim` instead of holding it: a distributed claim,
    /// which Entra ID sends in place of the groups of a user in more than 200.
    fn points_elsewhere(&self, claim: &str) -> bool {
        let names = self.rest.get("_claim_names").and_then(Value::as_object);
        names.is_some_and(|names| names.contains_key(claim))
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
        let names = self.aud.names();
        let for_us = names.contains(client) && (names.len() == 1 || self.azp.is_some());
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
            (
                "sign-in time",
                since.is_none_or(|since| {
                    let at = self.auth_time.map(seconds);
                    at.is_some_and(|at| since.saturating_since(at) <= SKEW)
                }),
            ),
        ];
        self.check(checks, now)?;
        Ok(User {
            id: self.sub,
            name: self.name,
            email: self.email,
        })
    }

    /// Who sends this access token of `issuer` to the service `audience` at `now`. The caller has
    /// checked the signature.
    ///
    /// # Errors
    ///
    /// [`TokenError`] when the token is not for that service, or not good any more.
    pub fn bearer(
        self,
        issuer: &str,
        audience: &str,
        now: Timestamp,
    ) -> Result<Bearer, TokenError> {
        let for_us = self.aud.names().iter().any(|name| name == audience);
        self.check([("issuer", self.iss == issuer), ("audience", for_us)], now)?;
        Ok(Bearer {
            user: self.sub,
            lasts: seconds(self.exp).saturating_since(now),
        })
    }

    /// Fails with the first of `checks` that is not good, or if the token is not good at `now`.
    fn check<const N: usize>(
        &self,
        checks: [(&'static str, bool); N],
        now: Timestamp,
    ) -> Result<(), TokenError> {
        let issued = seconds(self.iat).saturating_since(now) <= SKEW;
        let lasts = now.saturating_since(seconds(self.exp)) < SKEW;
        let times = [("expiry", lasts), ("issue time", issued)];
        match checks.into_iter().chain(times).find(|(_, good)| !good) {
            Some((claim, _)) => Err(TokenError(format!("the token has the wrong {claim}"))),
            None => Ok(()),
        }
    }
}

fn seconds(claim: u64) -> Timestamp {
    Timestamp::from_millis(claim.saturating_mul(1000))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn an_access_token_is_for_one_service_and_some_time() {
        let bearer = |aud: Value, now: u64| {
            let claims =
                json!({ "iss": "acme", "sub": "alice", "aud": aud, "iat": 100, "exp": 400 });
            let claims: Claims = serde_json::from_value(claims).unwrap();
            claims.bearer("acme", "state", Timestamp::from_millis(now * 1000))
        };
        let alice = bearer(json!(["desk", "state"]), 100).unwrap();
        assert_eq!(alice.user, "alice");
        assert_eq!(alice.lasts, Duration::from_secs(300));
        assert_eq!(bearer(json!("state"), 459).unwrap().lasts, Duration::ZERO);
        for (aud, now) in [("desk", 100), ("state", 460), ("state", 39)] {
            bearer(json!(aud), now).unwrap_err();
        }
    }
}
