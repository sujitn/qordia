//! Where documents are, and their keys.

use core::fmt;

use qordia_core::{AppKey, CoreError, Id, IdKind, IdRejection, Limit};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::store::StoreError;

/// Marker for [`PlatformId`].
pub enum PlatformKind {}
impl IdKind for PlatformKind {
    const NAME: &'static str = "platform";
}
/// The `platform.id` of a desk's manifest.
pub type PlatformId = Id<PlatformKind>;

/// A signed-in user, as their documents know them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserKey(Box<str>);

impl UserKey {
    /// The user `subject` of the sign-in provider `issuer`.
    #[must_use]
    pub fn of(issuer: &str, subject: &str) -> Self {
        let mut hash = Sha256::new();
        // With its length, so no two pairs hash the same text.
        hash.update(
            u64::try_from(issuer.len())
                .unwrap_or(u64::MAX)
                .to_le_bytes(),
        );
        hash.update(issuer);
        hash.update(subject);
        let hash = hash.finalize();
        Self(hash.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    /// Who uses a desk that nobody signs in to. No user of a provider has this key.
    #[must_use]
    pub fn anyone() -> Self {
        Self("anyone".into())
    }
}

/// Whose documents a place holds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    /// One user.
    User(UserKey),
    /// Everyone who uses the desk's state service.
    Team,
    /// Everyone on this computer.
    Machine,
}

/// A kind of document that a state service keeps too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SyncedKind {
    /// Saved workspaces, by name.
    Workspace,
    /// The values of state keys.
    State,
    /// The user's choices, such as their default workspace.
    Settings,
}

impl SyncedKind {
    /// Every kind.
    pub const ALL: [Self; 3] = [Self::Workspace, Self::Settings, Self::State];

    /// Its name in the state service's protocol.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::State => "state",
            Self::Settings => "settings",
        }
    }
}

/// What kind of documents a place holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// Documents the state service keeps too.
    Synced(SyncedKind),
    /// What the last sync of a place left on either side.
    Marks(SyncedKind),
    /// The desk as it was when it last closed.
    Session,
    /// State that must not leave this computer.
    Sensitive,
}

/// Where documents are. The runtime decides it, or the state service from an access token, and
/// never a page or a URL.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place {
    /// The desk they belong to.
    pub desk: PlatformId,
    /// Whose they are.
    pub owner: Owner,
    /// What they are.
    pub kind: Kind,
}

impl Place {
    /// The place's scope and kind in the state service's protocol, or `None` for one that never
    /// leaves this computer.
    #[must_use]
    pub const fn synced(&self) -> Option<(&'static str, SyncedKind)> {
        match (&self.owner, self.kind) {
            (Owner::User(_), Kind::Synced(kind)) => Some(("user", kind)),
            (Owner::Team, Kind::Synced(kind)) => Some(("team", kind)),
            _ => None,
        }
    }

    /// The place of `user` with this scope and kind in the protocol: the inverse of
    /// [`Self::synced`].
    #[must_use]
    pub fn at(desk: PlatformId, user: UserKey, scope: &str, kind: &str) -> Option<Self> {
        let owner = match scope {
            "user" => Owner::User(user),
            "team" => Owner::Team,
            _ => return None,
        };
        let kind = SyncedKind::ALL.into_iter().find(|it| it.name() == kind)?;
        let kind = Kind::Synced(kind);
        Some(Self { desk, owner, kind })
    }

    /// Every place of `user` that a state service has, the team's among them. Those with layouts come
    /// first, as a new computer waits for them.
    pub fn all_synced(desk: &PlatformId, user: &UserKey) -> impl Iterator<Item = Self> {
        SyncedKind::ALL.into_iter().flat_map(|kind| {
            [Owner::User(user.clone()), Owner::Team].map(|owner| Self {
                desk: desk.clone(),
                owner,
                kind: Kind::Synced(kind),
            })
        })
    }

    /// Checks that users may change what is in this place.
    ///
    /// # Errors
    ///
    /// [`StoreError::ReadOnly`] for the team's.
    pub fn check_writable(&self) -> Result<(), StoreError> {
        if self.owner == Owner::Team {
            return Err(StoreError::ReadOnly);
        }
        Ok(())
    }

    /// Where the marks for this place are, if it syncs.
    pub(crate) fn marks(&self) -> Option<Self> {
        let (_, kind) = self.synced()?;
        Some(Self {
            kind: Kind::Marks(kind),
            ..self.clone()
        })
    }
}

/// A name no other place has, for stores that keep places in one table.
impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/", self.desk)?;
        match &self.owner {
            Owner::User(UserKey(key)) => write!(f, "user.{key}/"),
            Owner::Team => f.write_str("team/"),
            Owner::Machine => f.write_str("machine/"),
        }?;
        match self.kind {
            Kind::Synced(kind) => f.write_str(kind.name()),
            Kind::Marks(kind) => write!(f, "marks.{}", kind.name()),
            Kind::Session => f.write_str("session"),
            Kind::Sensitive => f.write_str("sensitive"),
        }
    }
}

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

    fn place(desk: &str, owner: Owner, kind: Kind) -> Place {
        let desk = PlatformId::parse(desk).unwrap();
        Place { desk, owner, kind }
    }

    #[test]
    fn only_documents_of_users_and_teams_sync() {
        let alice = Owner::User(UserKey::of("https://login.example", "alice"));
        let state = Kind::Synced(SyncedKind::State);
        let user = place("trading", alice.clone(), state);
        assert_eq!(user.synced(), Some(("user", SyncedKind::State)));
        assert_eq!(user.marks().unwrap().kind, Kind::Marks(SyncedKind::State));
        assert_eq!(
            place("trading", Owner::Team, state).synced().unwrap().0,
            "team"
        );
        for (owner, kind) in [
            (Owner::Machine, state),
            (alice.clone(), Kind::Sensitive),
            (alice.clone(), Kind::Session),
            (alice, Kind::Marks(SyncedKind::State)),
        ] {
            assert_eq!(place("trading", owner, kind).synced(), None);
        }
    }

    #[test]
    fn a_place_is_where_its_scope_and_kind_say() {
        let alice = UserKey::of("https://login.example", "alice");
        let at = |scope, kind| {
            let desk = PlatformId::parse("trading").unwrap();
            Place::at(desk, alice.clone(), scope, kind)
        };
        for kind in SyncedKind::ALL {
            for owner in [Owner::User(alice.clone()), Owner::Team] {
                let place = place("trading", owner, Kind::Synced(kind));
                let (scope, kind) = place.synced().unwrap();
                assert_eq!(at(scope, kind.name()), Some(place));
            }
        }
        assert_eq!(at("machine", "state"), None);
        assert_eq!(at("user", "sensitive"), None);
    }

    #[test]
    fn users_of_two_providers_are_two_users() {
        let alice = UserKey::of("https://a.example", "alice");
        assert_ne!(alice, UserKey::of("https://b.example", "alice"));
        assert_ne!(UserKey::of("ab", "c"), UserKey::of("a", "bc"));
        assert_ne!(alice, UserKey::anyone());
    }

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

        #[test]
        fn places_have_their_own_names(
            a in "[a-z/.-]{1,12}", b in "[a-z/.-]{1,12}", kind in 0usize..6, other in 0usize..6,
        ) {
            let kinds = [
                (Owner::Team, Kind::Synced(SyncedKind::State)),
                (Owner::Machine, Kind::Synced(SyncedKind::State)),
                (Owner::User(UserKey::anyone()), Kind::Marks(SyncedKind::State)),
                (Owner::User(UserKey::anyone()), Kind::Synced(SyncedKind::State)),
                (Owner::User(UserKey::anyone()), Kind::Session),
                (Owner::User(UserKey::anyone()), Kind::Sensitive),
            ];
            let at = |desk: &str, i: usize| {
                let (owner, kind) = kinds[i].clone();
                place(desk, owner, kind)
            };
            let (a, b) = (at(&a, kind), at(&b, other));
            prop_assert_eq!(a == b, a.to_string() == b.to_string());
        }
    }
}
