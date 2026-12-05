//! Where documents are.

use core::fmt;

use qordia_core::{Id, IdKind};
use qordia_types::state_v1::{DocumentKind, DocumentScope};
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
    /// Themes, by name.
    Theme,
}

impl SyncedKind {
    /// Every kind.
    pub const ALL: [Self; 4] = [Self::Workspace, Self::Settings, Self::State, Self::Theme];
}

/// Its name in the state service's protocol.
impl From<SyncedKind> for DocumentKind {
    fn from(kind: SyncedKind) -> Self {
        match kind {
            SyncedKind::Workspace => Self::Workspace,
            SyncedKind::State => Self::State,
            SyncedKind::Settings => Self::Settings,
            SyncedKind::Theme => Self::Theme,
        }
    }
}

/// The schema's list of kinds, so one added there does not build until it is here too.
impl From<DocumentKind> for SyncedKind {
    fn from(kind: DocumentKind) -> Self {
        match kind {
            DocumentKind::Workspace => Self::Workspace,
            DocumentKind::State => Self::State,
            DocumentKind::Settings => Self::Settings,
            DocumentKind::Theme => Self::Theme,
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
    pub const fn synced(&self) -> Option<(DocumentScope, SyncedKind)> {
        match (&self.owner, self.kind) {
            (Owner::User(_), Kind::Synced(kind)) => Some((DocumentScope::User, kind)),
            (Owner::Team, Kind::Synced(kind)) => Some((DocumentScope::Team, kind)),
            _ => None,
        }
    }

    /// The place of `user` with this scope and kind in the protocol: the inverse of
    /// [`Self::synced`].
    #[must_use]
    pub fn at(desk: PlatformId, user: UserKey, scope: &str, kind: &str) -> Option<Self> {
        let owner = match scope.parse::<DocumentScope>().ok()? {
            DocumentScope::User => Owner::User(user),
            DocumentScope::Team => Owner::Team,
        };
        let kind = Kind::Synced(kind.parse::<DocumentKind>().ok()?.into());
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
            Kind::Synced(kind) => write!(f, "{}", DocumentKind::from(kind)),
            Kind::Marks(kind) => write!(f, "marks.{}", DocumentKind::from(kind)),
            Kind::Session => f.write_str("session"),
            Kind::Sensitive => f.write_str("sensitive"),
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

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
        assert_eq!(
            user.synced(),
            Some((DocumentScope::User, SyncedKind::State))
        );
        assert_eq!(user.marks().unwrap().kind, Kind::Marks(SyncedKind::State));
        assert_eq!(
            place("trading", Owner::Team, state).synced().unwrap().0,
            DocumentScope::Team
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
        let at = |scope: &str, kind: &str| {
            let desk = PlatformId::parse("trading").unwrap();
            Place::at(desk, alice.clone(), scope, kind)
        };
        for kind in SyncedKind::ALL {
            for owner in [Owner::User(alice.clone()), Owner::Team] {
                let place = place("trading", owner, Kind::Synced(kind));
                let (scope, kind) = place.synced().unwrap();
                let kind = DocumentKind::from(kind).to_string();
                assert_eq!(at(&scope.to_string(), &kind), Some(place));
            }
        }
        assert_eq!(at("machine", "state"), None);
        assert_eq!(at("user", "sensitive"), None);
    }

    /// `@qordia/storage-provider-kit` has the same names, so the Rust and Node servers share one
    /// database.
    #[test]
    fn places_are_named_as_the_node_server_names_them() {
        let alice = UserKey::of("https://login.example", "alice");
        let key = "7fed9e998d3d156cc6b26f2dbf3c0ed7f7f1ee0ce74b14fa3e283eaf713c2de0";
        let workspace = place(
            "trading",
            Owner::User(alice),
            Kind::Synced(SyncedKind::Workspace),
        );
        assert_eq!(
            workspace.to_string(),
            format!("trading/user.{key}/workspace")
        );
        let theme = place("trading", Owner::Team, Kind::Synced(SyncedKind::Theme));
        assert_eq!(theme.to_string(), "trading/team/theme");
        let desk = "d".repeat(qordia_core::Limit::IdLength.max());
        let user = || Owner::User(UserKey::of("", ""));
        let lengths = SyncedKind::ALL.map(|kind| place(&desk, user(), Kind::Synced(kind)));
        let longest = lengths.iter().map(|it| it.to_string().len()).max();
        assert_eq!(longest, Some(336));
    }

    #[test]
    fn users_of_two_providers_are_two_users() {
        let alice = UserKey::of("https://a.example", "alice");
        assert_ne!(alice, UserKey::of("https://b.example", "alice"));
        assert_ne!(UserKey::of("ab", "c"), UserKey::of("a", "bc"));
        assert_ne!(alice, UserKey::anyone());
    }

    proptest! {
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
