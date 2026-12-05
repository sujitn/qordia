//! The `StateStore` port, and the documents it keeps.

use core::error::Error;

use qordia_core::{Classify, CoreError, ErrorCode, Limit, describe, json_length};
use qordia_types::state_v1::StateDocument;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::key::Key;
use crate::place::Place;

/// The `StateStore` port: documents, each replaced only by someone who knows the one there. The
/// desk's database, its state service and the service's own database implement it, and `fakes` has
/// the tests every one of them must pass.
pub trait StateStore: Send + Sync {
    /// The document at `key`, if there is one.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read.
    fn read(&self, place: &Place, key: &Key) -> Result<Option<Stored>, StoreError>;

    /// Keeps `document` at `key`, if what is there is as `expected`. Returns its etag.
    ///
    /// # Errors
    ///
    /// [`StoreError::Stale`] when it is not, and another [`StoreError`] when the store does not
    /// take the document.
    fn write(
        &self,
        place: &Place,
        key: &Key,
        document: &StateDocument,
        expected: &Expected,
    ) -> Result<Etag, StoreError>;

    /// Removes the document at `key`, if its etag is still `expected`.
    ///
    /// # Errors
    ///
    /// As [`Self::write`].
    fn remove(&self, place: &Place, key: &Key, expected: &Etag) -> Result<(), StoreError>;

    /// The keys in `place` after `after`, in byte order, at most [`Limit::DocumentsPerPage`].
    ///
    /// # Errors
    ///
    /// As [`Self::read`].
    fn list(&self, place: &Place, after: Option<&Key>) -> Result<Page, StoreError>;
}

/// Names one version of a document. No two versions share one, even after the document was
/// removed and made again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Etag(pub Box<str>);

/// What must be at a key for a write to go ahead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expected {
    /// Nothing.
    Absent,
    /// The document with this etag.
    Is(Etag),
}

impl From<Option<Etag>> for Expected {
    fn from(etag: Option<Etag>) -> Self {
        etag.map_or(Self::Absent, Self::Is)
    }
}

/// A document, and which version it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    /// The document.
    pub document: StateDocument,
    /// Its etag.
    pub etag: Etag,
}

impl Stored {
    /// The document that a store has as `json`.
    ///
    /// # Errors
    ///
    /// As [`decode`].
    pub fn read(etag: Etag, json: &[u8]) -> Result<Self, StoreError> {
        let document = decode(json)?;
        Ok(Self { document, etag })
    }
}

/// Some of the keys in a place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// Each key, with the etag of its document.
    pub entries: Vec<(Key, Etag)>,
    /// What to list after for the rest, if there is more.
    pub next: Option<Key>,
}

impl Page {
    /// How many entries a store reads for [`Self::cut`]: one more than a page has.
    #[must_use]
    pub fn rows() -> i64 {
        i64::try_from(Limit::DocumentsPerPage.max() + 1).unwrap_or(i64::MAX)
    }

    /// The page that starts with `entries`.
    #[must_use]
    pub fn cut(mut entries: Vec<(Key, Etag)>) -> Self {
        let max = Limit::DocumentsPerPage.max();
        let more = entries.len() > max;
        entries.truncate(max);
        let next = entries.last().filter(|_| more).map(|(key, _)| key.clone());
        Self { entries, next }
    }
}

/// Why a store did not do what it was asked.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// Someone else has changed the document.
    #[error("the document has changed since it was read")]
    Stale,
    /// A newer version of Qordia saved the workspace.
    #[error("a newer version of Qordia saved this workspace")]
    Newer,
    /// The key has a value that may leave this computer.
    #[error("this key has a value that is not sensitive: delete it first, or use another key")]
    NotSensitive,
    /// A cap was reached.
    #[error(transparent)]
    Limit(#[from] CoreError),
    /// Users may not change the team's documents.
    #[error("the team's documents are read-only")]
    ReadOnly,
    /// The user may not do that.
    #[error("the state service refused: {0}")]
    Denied(String),
    /// The state service does not know the user. A new access token may help.
    #[error("the state service does not know the user: {0}")]
    Unauthenticated(String),
    /// The store cannot be reached.
    #[error("the store cannot be reached: {0}")]
    Unavailable(String),
    /// The store holds or sent something that is no document.
    #[error("the store has a malformed document: {0}")]
    Invalid(String),
}

impl StoreError {
    /// The store cannot be reached, because of `error`.
    #[must_use]
    pub fn unavailable(error: &(dyn Error + 'static)) -> Self {
        Self::Unavailable(describe(error))
    }

    /// Whether other documents would fail too.
    #[must_use]
    pub const fn is_down(&self) -> bool {
        matches!(self, Self::Unavailable(_) | Self::Unauthenticated(_))
    }
}

impl Classify for StoreError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::Stale | Self::Newer | Self::NotSensitive => ErrorCode::Conflict,
            Self::Limit(error) => error.code(),
            Self::ReadOnly | Self::Denied(_) => ErrorCode::PermissionDenied,
            Self::Unauthenticated(_) => ErrorCode::Unauthenticated,
            Self::Unavailable(_) => ErrorCode::Unavailable,
            Self::Invalid(_) => ErrorCode::Internal,
        }
    }
}

/// Checks a value that an app wants kept.
///
/// # Errors
///
/// [`CoreError::LimitExceeded`] above [`Limit::StateBytes`] or [`Limit::StateDepth`].
pub fn check_value(value: &Value) -> Result<(), CoreError> {
    Limit::StateBytes.check(json_length(value))?;
    Limit::StateDepth.check(depth(value))
}

/// How many levels of arrays and objects `value` has.
pub(crate) fn depth(value: &Value) -> usize {
    let mut deepest = 0;
    let mut rest = vec![(value, 0)];
    // Each pass takes one of the values in it.
    while let Some((value, above)) = rest.pop() {
        let depth = above + 1;
        match value {
            Value::Array(items) => rest.extend(items.iter().map(|item| (item, depth))),
            Value::Object(fields) => rest.extend(fields.values().map(|field| (field, depth))),
            _ => continue,
        }
        deepest = deepest.max(depth);
    }
    deepest
}

/// `document` as JSON.
///
/// # Errors
///
/// [`StoreError::Limit`] when that is longer than [`Limit::DocumentBytes`], or deeper than
/// [`Limit::DocumentDepth`].
pub fn encode(document: &StateDocument) -> Result<String, StoreError> {
    Limit::DocumentDepth.check(depth(&document.value))?;
    let json = serde_json::to_string(document);
    let json = json.map_err(|error| StoreError::Invalid(error.to_string()))?;
    Limit::DocumentBytes.check(json.len())?;
    Ok(json)
}

/// The document in `json`.
///
/// # Errors
///
/// [`StoreError::Limit`] when `json` is longer than [`Limit::DocumentBytes`], and
/// [`StoreError::Invalid`] when it is no document.
pub fn decode(json: &[u8]) -> Result<StateDocument, StoreError> {
    Limit::DocumentBytes.check(json.len())?;
    serde_json::from_slice(json).map_err(|error| StoreError::Invalid(error.to_string()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn values_of_apps_are_neither_too_long_nor_too_deep() {
        let long = |bytes: usize| Value::String("x".repeat(bytes - 2));
        let max = Limit::StateBytes.max();
        check_value(&long(max)).unwrap();
        check_value(&long(max + 1)).unwrap_err();
        let deep = |levels| (1..levels).fold(json!([1]), |value, _| json!([value]));
        let max = Limit::StateDepth.max();
        check_value(&deep(max)).unwrap();
        check_value(&deep(max + 1)).unwrap_err();
    }
}
