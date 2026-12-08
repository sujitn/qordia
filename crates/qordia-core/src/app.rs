//! Ids for apps, their running instances and their scopes, shared by every domain crate.

use core::fmt;

use crate::error::{CoreError, IdRejection};
use crate::id::{Id, IdKind};
use crate::limits::Limit;

/// Marker for [`AppId`].
pub enum App {}
impl IdKind for App {
    const NAME: &'static str = "app";
}
/// The `appId` of an app in the manifest (FDC3 `AppIdentifier.appId`).
pub type AppId = Id<App>;

/// Marker for [`InstanceId`].
pub enum Instance {}
impl IdKind for Instance {
    const NAME: &'static str = "instance";
}
/// One running instance of an app (FDC3 `AppIdentifier.instanceId`).
pub type InstanceId = Id<Instance>;

/// An app id without its directory: `chart@apps.acme.example` is `chart`. FDC3 finds an app by
/// either.
#[must_use]
pub fn without_directory(app_id: &str) -> &str {
    app_id.split_once('@').map_or(app_id, |(name, _)| name)
}

/// Marker for [`Scope`].
pub enum ScopeKind {}
impl IdKind for ScopeKind {
    const NAME: &'static str = "scope";
}
/// An OAuth scope: what an access token is good for.
pub type Scope = Id<ScopeKind>;

/// An app id reduced to lowercase ASCII letters, digits and `-`, so it can go into window
/// labels, URL schemes and host names. It starts and ends with a letter or digit, and is at
/// most [`Limit::AppKeyLength`] bytes so that a short prefix still fits a 63-byte DNS label.
///
/// The mapping is not injective: `Blotter` and `blotter` share the key `blotter`. Whoever
/// holds a set of apps must reject such pairs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AppKey(Box<str>);

impl AppKey {
    /// The key of `app`.
    ///
    /// # Errors
    ///
    /// [`CoreError::LimitExceeded`] when the id is longer than [`Limit::AppKeyLength`], and
    /// [`CoreError::InvalidId`] when it starts or ends with a character other than a letter
    /// or digit.
    pub fn of(app: &AppId) -> Result<Self, CoreError> {
        let raw = app.as_str();
        Limit::AppKeyLength.check(raw.len())?;
        let edges = [raw.chars().next(), raw.chars().next_back()];
        if let Some(c) = edges
            .into_iter()
            .flatten()
            .find(|c| !c.is_ascii_alphanumeric())
        {
            return Err(CoreError::InvalidId {
                kind: "app key",
                reason: IdRejection::Edge(c),
            });
        }
        let key: String = raw
            .chars()
            .map(|c| match c {
                'a'..='z' | '0'..='9' => c,
                'A'..='Z' => c.to_ascii_lowercase(),
                _ => '-',
            })
            .collect();
        debug_assert_eq!(
            key.len(),
            raw.len(),
            "ids are ASCII, so the key keeps its length"
        );
        Ok(Self(key.into_boxed_str()))
    }

    /// The key as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AppKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn key(raw: &str) -> Result<AppKey, CoreError> {
        AppKey::of(&AppId::parse(raw).unwrap())
    }

    #[test]
    fn keys_are_lowercase_with_punctuation_as_hyphens() {
        let cases = [
            ("blotter", "blotter"),
            ("Blotter", "blotter"),
            ("com.acme.Chart", "com-acme-chart"),
            ("news@acme.example", "news-acme-example"),
            ("a/b:c_d", "a-b-c-d"),
        ];
        for (raw, expected) in cases {
            assert_eq!(key(raw).unwrap().as_str(), expected, "{raw}");
        }
        assert_eq!(key("x9").unwrap().to_string(), "x9");
    }

    #[test]
    fn edges_must_be_letters_or_digits() {
        for raw in ["-x", "x.", "_x_", "@"] {
            assert!(
                matches!(
                    key(raw),
                    Err(CoreError::InvalidId {
                        kind: "app key",
                        reason: IdRejection::Edge(_)
                    })
                ),
                "{raw}"
            );
        }
    }

    #[test]
    fn key_length_limit_is_enforced_at_the_boundary() {
        let max = Limit::AppKeyLength.max();
        assert!(key(&"a".repeat(max)).is_ok());
        assert_eq!(
            key(&"a".repeat(max + 1)),
            Err(CoreError::LimitExceeded {
                limit: Limit::AppKeyLength,
                max,
                actual: max + 1
            })
        );
    }

    proptest! {
        #[test]
        fn every_key_is_label_and_host_safe(raw in "[A-Za-z0-9]([!-~]{0,57}[A-Za-z0-9])?") {
            let key = key(&raw).unwrap();
            prop_assert_eq!(key.as_str().len(), raw.len());
            prop_assert!(key.as_str().bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
            prop_assert!(!key.as_str().starts_with('-') && !key.as_str().ends_with('-'));
        }
    }
}
