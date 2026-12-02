//! Typed ids: one generic, validated newtype instead of bare strings or macros.

use core::cmp::Ordering;
use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;

use crate::error::{CoreError, IdRejection};
use crate::id_gen::IdGen;
use crate::limits::Limit;

/// Names a family of ids. Implement it on an uninhabited marker type:
///
/// ```
/// use qordia_core::{Id, IdKind};
///
/// /// Marker for app ids.
/// pub enum App {}
/// impl IdKind for App {
///     const NAME: &'static str = "app";
/// }
/// pub type AppId = Id<App>;
///
/// assert_eq!(AppId::parse("blotter").map(|id| id.to_string()), Ok("blotter".to_owned()));
/// ```
pub trait IdKind {
    /// Short name used in errors and debug output, such as `"app"`.
    const NAME: &'static str;
}

/// A validated id of kind `K`: non-empty, at most [`Limit::IdLength`] bytes, and visible
/// ASCII only, so two ids that look the same are the same (no spaces, control characters,
/// zero-width or bidi characters). Ids of different kinds cannot be mixed up.
pub struct Id<K> {
    value: Box<str>,
    kind: PhantomData<fn() -> K>,
}

impl<K: IdKind> Id<K> {
    /// Parses and validates a raw id.
    ///
    /// # Errors
    ///
    /// [`CoreError::InvalidId`] for an empty string or a forbidden character, and
    /// [`CoreError::LimitExceeded`] when the id is longer than [`Limit::IdLength`].
    pub fn parse(raw: &str) -> Result<Self, CoreError> {
        if raw.is_empty() {
            return Err(Self::rejected(IdRejection::Empty));
        }
        Limit::IdLength.check(raw.len())?;
        if let Some(c) = raw.chars().find(|c| !c.is_ascii_graphic()) {
            return Err(Self::rejected(IdRejection::ForbiddenChar(c)));
        }
        Ok(Self::from_valid(raw.into()))
    }

    /// Creates a fresh id from the [`IdGen`] port, formatted as 8-4-4-4-12 lowercase hex.
    #[must_use]
    pub fn generate(ids: &dyn IdGen) -> Self {
        let v = ids.next_u128();
        let text = format!(
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            v >> 96,
            (v >> 80) & 0xffff,
            (v >> 64) & 0xffff,
            (v >> 48) & 0xffff,
            v & 0xffff_ffff_ffff
        );
        debug_assert_eq!(text.len(), 36, "generated ids have a fixed width");
        Self::from_valid(text.into_boxed_str())
    }

    /// The id as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.value
    }

    fn from_valid(value: Box<str>) -> Self {
        debug_assert!(!value.is_empty() && value.len() <= Limit::IdLength.max());
        Self {
            value,
            kind: PhantomData,
        }
    }

    fn rejected(reason: IdRejection) -> CoreError {
        CoreError::InvalidId {
            kind: K::NAME,
            reason,
        }
    }
}

// Manual impls: derives would wrongly require `K` itself to implement each trait.
impl<K> Clone for Id<K> {
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone(),
            kind: PhantomData,
        }
    }
}

impl<K> PartialEq for Id<K> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl<K> Eq for Id<K> {}

impl<K> PartialOrd for Id<K> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<K> Ord for Id<K> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.value.cmp(&other.value)
    }
}

impl<K> Hash for Id<K> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.value.hash(state);
    }
}

impl<K: IdKind> fmt::Debug for Id<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}({:?})", K::NAME, self.value)
    }
}

impl<K> fmt::Display for Id<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::SequentialIdGen;
    use proptest::prelude::*;

    enum Test {}
    impl IdKind for Test {
        const NAME: &'static str = "test";
    }
    type TestId = Id<Test>;

    #[test]
    fn rejects_empty_and_forbidden_characters() {
        let empty = CoreError::InvalidId {
            kind: "test",
            reason: IdRejection::Empty,
        };
        assert_eq!(TestId::parse(""), Err(empty));
        // Whitespace, control, zero-width, bidi override and non-ASCII look-alikes.
        let spoofable = ["blotter\u{200B}", "\u{202E}x", "caf\u{e9}"];
        for bad in ["a b", "a\tb", "a\nb", "a\u{7}b"]
            .into_iter()
            .chain(spoofable)
        {
            assert!(
                matches!(
                    TestId::parse(bad),
                    Err(CoreError::InvalidId {
                        reason: IdRejection::ForbiddenChar(_),
                        ..
                    })
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn id_length_limit_is_enforced_at_the_boundary() {
        let max = Limit::IdLength.max();
        assert!(TestId::parse(&"a".repeat(max)).is_ok());
        assert_eq!(
            TestId::parse(&"a".repeat(max + 1)),
            Err(CoreError::LimitExceeded {
                limit: Limit::IdLength,
                max,
                actual: max + 1
            })
        );
    }

    #[test]
    fn generated_ids_are_formatted_and_sequential() {
        let ids = SequentialIdGen::new();
        let first = TestId::generate(&ids);
        let second = TestId::generate(&ids);
        assert_eq!(first.as_str(), "00000000-0000-0000-0000-000000000001");
        assert_eq!(second.as_str(), "00000000-0000-0000-0000-000000000002");
        assert!(first < second);
        assert_eq!(
            format!("{first:?}"),
            "test(\"00000000-0000-0000-0000-000000000001\")"
        );
    }

    #[test]
    fn clones_and_hashes_follow_the_value() {
        use std::collections::HashSet;
        let id = TestId::parse("x").unwrap();
        let set: HashSet<TestId> = [id.clone(), id.clone()].into_iter().collect();
        assert_eq!(set.len(), 1);
    }

    proptest! {
        #[test]
        fn parse_round_trips_any_valid_id(raw in "[A-Za-z0-9._:/@-]{1,256}") {
            let id = TestId::parse(&raw).unwrap();
            prop_assert_eq!(id.as_str(), raw.as_str());
            prop_assert_eq!(id.to_string(), raw);
        }

        #[test]
        fn generate_always_yields_a_parseable_id(start in any::<u64>()) {
            let ids = SequentialIdGen::starting_at(start);
            let id = TestId::generate(&ids);
            prop_assert_eq!(TestId::parse(id.as_str()), Ok(id));
        }
    }
}
