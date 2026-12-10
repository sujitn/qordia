//! The token a place that audit records or telemetry go to takes, from the computer's keyring.

use std::cell::OnceCell;
use std::sync::Arc;

use qordia_auth::{SecretStore, SecretString, authorization, endpoint_entry};
use url::Url;

/// The token kept for one place, read when first needed, so that a desk started again, which hands
/// over at once, never reads it.
pub(crate) struct Token {
    entry: String,
    scheme: &'static str,
    secrets: Option<Arc<dyn SecretStore>>,
    read: OnceCell<Option<SecretString>>,
}

impl Token {
    /// The token `secrets` keep for the origin of `url`, sent after `scheme`, such as `Bearer`.
    pub(crate) fn new(
        url: &Url,
        scheme: &'static str,
        secrets: Option<Arc<dyn SecretStore>>,
    ) -> Self {
        Self {
            entry: endpoint_entry(&url.origin().ascii_serialization()),
            scheme,
            secrets,
            read: OnceCell::new(),
        }
    }

    /// The `Authorization` to send, if a token is kept. One that cannot be read is logged, and
    /// requests go without it.
    pub(crate) fn authorization(&self) -> Option<&SecretString> {
        let read = self.read.get_or_init(|| {
            let kept = self.secrets.as_ref()?.load(&self.entry);
            let kept = kept.unwrap_or_else(|error| {
                tracing::warn!(%error, entry = self.entry, "cannot read a token, so requests go without it");
                None
            })?;
            authorization(&kept, self.scheme)
        });
        read.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use qordia_auth::ExposeSecret as _;
    use qordia_auth::fakes::MemorySecrets;

    use super::*;

    #[test]
    fn the_token_is_kept_for_the_origin_and_read_once() {
        let secrets = Arc::new(MemorySecrets::default());
        let entry = "endpoint:https://siem.acme.example:8088";
        secrets.save(entry, &"abc".into()).unwrap();
        let url = Url::parse("https://siem.acme.example:8088/services/collector/event").unwrap();
        let token = Token::new(&url, "Splunk", Some(secrets.clone()));
        assert_eq!(token.authorization().unwrap().expose_secret(), "Splunk abc");
        secrets.clear(entry).unwrap();
        assert_eq!(token.authorization().unwrap().expose_secret(), "Splunk abc");
        let none = Token::new(&url, "Bearer", None);
        assert!(none.authorization().is_none());
    }
}
