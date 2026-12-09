//! The session as the secret store keeps it between runs.

use qordia_core::Timestamp;
use qordia_manifest::Roles;
use qordia_types::User;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};

use crate::secret::RefreshToken;
use crate::session::Live;
use crate::tokens::Tokens;

#[derive(Serialize, Deserialize)]
struct Stored {
    user: User,
    since: u64,
    #[serde(rename = "scopes")]
    fingerprint: String,
    refresh: String,
    /// When the provider last confirmed the session. Left out before E3, when it counts as at
    /// sign-in.
    heard: Option<u64>,
    /// The user's roles, each by where it is among the desk's, as the secret store has little
    /// room. The session goes on only while the desk grants the same roles, so each stays put.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    roles: Vec<usize>,
}

/// What to keep of `live`, whose roles are among the desk's `roles`, or `None` when it cannot be
/// written as JSON.
pub(crate) fn write(live: &Live, roles: Option<&Roles>) -> Option<SecretString> {
    let granted = numbered(roles).filter(|(_, name)| live.roles.contains(*name));
    let stored = Stored {
        user: live.user.clone(),
        since: live.since.as_millis(),
        fingerprint: live.fingerprint.clone(),
        refresh: live.refresh.expose().to_owned(),
        heard: Some(live.heard.as_millis()),
        roles: granted.map(|(at, _)| at).collect(),
    };
    serde_json::to_string(&stored).ok().map(SecretString::from)
}

/// The session `stored` holds, with the user's roles among the desk's `roles`, or `None` when
/// this version cannot read it. The provider has not been asked yet.
pub(crate) fn read(stored: &SecretString, roles: Option<&Roles>) -> Option<Live> {
    let stored: Stored = serde_json::from_str(stored.expose_secret()).ok()?;
    let granted = numbered(roles).filter(|(at, _)| stored.roles.contains(at));
    Some(Live {
        user: stored.user,
        roles: granted.map(|(_, name)| name.clone()).collect(),
        missing: None,
        since: Timestamp::from_millis(stored.since),
        heard: Timestamp::from_millis(stored.heard.unwrap_or(stored.since)),
        refresh: RefreshToken::new(stored.refresh),
        fingerprint: stored.fingerprint,
        tokens: Tokens::default(),
        due: Timestamp::EPOCH,
    })
}

/// The desk's `roles`, each with where it is among them.
fn numbered(roles: Option<&Roles>) -> impl Iterator<Item = (usize, &String)> {
    roles
        .into_iter()
        .flat_map(|roles| roles.grants.keys())
        .enumerate()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As a desk before E3 kept it, without when the provider last confirmed the session.
    const BEFORE_E3: &str = r#"{"user":{"id":"alice"},"since":1000,"scopes":"x","refresh":"r"}"#;

    #[test]
    fn a_session_kept_before_e3_was_last_confirmed_at_sign_in() {
        let live = read(&SecretString::from(BEFORE_E3), None).unwrap();
        assert_eq!(live.heard, Timestamp::from_millis(1000));
    }
}
