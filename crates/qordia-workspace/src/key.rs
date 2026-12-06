//! The keys of documents in their places.

use core::fmt;

use qordia_core::{AppKey, CoreError, IdRejection, Limit};
use serde::{Deserialize, Serialize};

use crate::store::StoreError;

/// The key of a document in its place: 1 to [`Limit::DocumentKeyBytes`] bytes of UTF-8 with no
/// control characters, and no white space at either end. Not `.` or `..`, which URLs resolve.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Key(Box<str>);

impl TryFrom<String> for Key {
    type Error = CoreError;

    fn try_from(name: String) -> Result<Self, CoreError> {
        Self::parse(&name)
    }
}

impl Key {
    /// The key `name`, such as a workspace's.
    ///
    /// # Errors
    ///
    /// [`CoreError`] for a name that is no key.
    pub fn parse(name: &str) -> Result<Self, CoreError> {
        Self::within("", name)
    }

    /// The key of the state `name` that only the app `app` has.
    ///
    /// # Errors
    ///
    /// As [`Self::parse`].
    pub fn of_app(app: &AppKey, name: &str) -> Result<Self, CoreError> {
        Self::within(&format!("app/{app}/"), name)
    }

    /// The key of the state `name` that apps share.
    ///
    /// # Errors
    ///
    /// As [`Self::parse`].
    pub fn shared(name: &str) -> Result<Self, CoreError> {
        Self::within("shared/", name)
    }

    /// The key of the setting `name` of the module whose key is `module`.
    ///
    /// # Errors
    ///
    /// As [`Self::parse`].
    pub fn of_module_setting(module: &AppKey, name: &str) -> Result<Self, CoreError> {
        Self::within(&format!("module/{module}/"), name)
    }

    /// The key of the module and the name of the setting with this key, if it is a module's.
    pub(crate) fn module_setting(&self) -> Option<(&str, &str)> {
        self.0.strip_prefix("module/")?.split_once('/')
    }

    /// What apps call the state with this key, and the app whose own it is, if they do not share it.
    pub(crate) fn state(&self) -> Option<(&str, Option<&str>)> {
        if let Some(name) = self.0.strip_prefix("shared/") {
            return Some((name, None));
        }
        let (app, name) = self.0.strip_prefix("app/")?.split_once('/')?;
        Some((name, Some(app)))
    }

    /// The key that a store or a state service gave.
    ///
    /// # Errors
    ///
    /// [`StoreError::Invalid`] for a name that is no key.
    pub fn stored(name: &str) -> Result<Self, StoreError> {
        Self::parse(name).map_err(|error| StoreError::Invalid(error.to_string()))
    }

    /// The key as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn within(prefix: &str, name: &str) -> Result<Self, CoreError> {
        let rejected = |reason| CoreError::InvalidId {
            kind: "document key",
            reason,
        };
        let edges = [name.chars().next(), name.chars().next_back()];
        if let Some(c) = edges.into_iter().flatten().find(|c| c.is_whitespace()) {
            return Err(rejected(IdRejection::Edge(c)));
        }
        if let Some(c) = name.chars().find(|c| c.is_control()) {
            return Err(rejected(IdRejection::ForbiddenChar(c)));
        }
        if name.is_empty() {
            return Err(rejected(IdRejection::Empty));
        }
        if matches!(name, "." | "..") {
            return Err(rejected(IdRejection::Edge('.')));
        }
        Limit::DocumentKeyBytes.check(prefix.len() + name.len())?;
        Ok(Self(format!("{prefix}{name}").into_boxed_str()))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use qordia_core::AppId;

    use super::*;

    #[test]
    fn keys_are_plain_names() {
        assert_eq!(Key::parse("Morning FX").unwrap().as_str(), "Morning FX");
        assert_eq!(Key::parse("börse/1").unwrap().to_string(), "börse/1");
        for name in ["", " morning", "morning\t", "a\nb", ".", ".."] {
            assert!(Key::parse(name).is_err(), "{name:?}");
        }
        let max = Limit::DocumentKeyBytes.max();
        assert!(Key::parse(&"k".repeat(max)).is_ok());
        assert!(Key::parse(&"k".repeat(max + 1)).is_err());
        assert!(Key::shared(&"k".repeat(max)).is_err(), "with its prefix");
    }

    proptest! {
        #[test]
        fn no_name_reaches_another_apps_state(
            name in "(app/chart/|shared/)?[a-z/]{1,9}",
            other in "(app/blotter/|shared/)?[a-z/]{1,9}",
        ) {
            let app = |id: &str| AppKey::of(&AppId::parse(id).unwrap()).unwrap();
            let blotter = Key::of_app(&app("blotter"), &name).unwrap();
            prop_assert!(Key::of_app(&app("chart"), &other).ok() != Some(blotter.clone()));
            prop_assert!(Key::shared(&other).ok() != Some(blotter));
        }
    }
}
