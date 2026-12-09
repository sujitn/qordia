//! The session as the secret store keeps it between runs.

use qordia_core::Timestamp;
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
    scopes: String,
    refresh: String,
    /// When the provider last confirmed the session. Left out before E3, when it counts as at
    /// sign-in.
    heard: Option<u64>,
}

/// What to keep of `live`, or `None` when it cannot be written as JSON.
pub(crate) fn write(live: &Live) -> Option<SecretString> {
    let stored = Stored {
        user: live.user.clone(),
        since: live.since.as_millis(),
        scopes: live.scopes.clone(),
        refresh: live.refresh.expose().to_owned(),
        heard: Some(live.heard.as_millis()),
    };
    serde_json::to_string(&stored).ok().map(SecretString::from)
}

/// The session `stored` holds, or `None` when this version cannot read it. The provider has not
/// been asked yet.
pub(crate) fn read(stored: &SecretString) -> Option<Live> {
    let stored: Stored = serde_json::from_str(stored.expose_secret()).ok()?;
    Some(Live {
        user: stored.user,
        since: Timestamp::from_millis(stored.since),
        heard: Timestamp::from_millis(stored.heard.unwrap_or(stored.since)),
        refresh: RefreshToken::new(stored.refresh),
        scopes: stored.scopes,
        tokens: Tokens::default(),
        due: Timestamp::EPOCH,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As a desk before E3 kept it, without when the provider last confirmed the session.
    const BEFORE_E3: &str = r#"{"user":{"id":"alice"},"since":1000,"scopes":"x","refresh":"r"}"#;

    #[test]
    fn a_session_kept_before_e3_was_last_confirmed_at_sign_in() {
        let live = read(&SecretString::from(BEFORE_E3)).unwrap();
        assert_eq!(live.heard, Timestamp::from_millis(1000));
    }
}
