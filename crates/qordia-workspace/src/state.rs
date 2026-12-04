//! State that apps keep: where each key is, and how a value stays on this computer.

use qordia_core::{AppKey, CoreError, Limit, Timestamp};
use qordia_types::state_event_v1::StateScope;
use serde_json::Value;

use crate::place::{Key, Kind, Owner, Place, PlatformId, SyncedKind, UserKey};
use crate::save::Documents;
use crate::store::{StoreError, Stored, check_value};
use crate::sync::entries;

/// A state key: the place and the key of its document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateKey {
    place: Place,
    key: Key,
}

impl StateKey {
    /// What `app` calls `name` in `scope`, for `user` of the desk.
    ///
    /// # Errors
    ///
    /// [`CoreError`] for a name that is no key.
    pub fn new(
        desk: PlatformId,
        user: UserKey,
        app: &AppKey,
        scope: StateScope,
        name: &str,
    ) -> Result<Self, CoreError> {
        let owner = match scope {
            StateScope::App | StateScope::User => Owner::User(user),
            StateScope::Team => Owner::Team,
            StateScope::Machine => Owner::Machine,
        };
        let key = match scope {
            StateScope::App => Key::of_app(app, name)?,
            _ => Key::shared(name)?,
        };
        let kind = Kind::Synced(SyncedKind::State);
        let place = Place { desk, owner, kind };
        Ok(Self { place, key })
    }

    /// Where it is when it is sensitive, and otherwise.
    fn places(&self) -> [Place; 2] {
        let hidden = Place {
            kind: Kind::Sensitive,
            ..self.place.clone()
        };
        [hidden, self.place.clone()]
    }
}

impl Documents {
    /// The value of `at`, if it has one.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read.
    pub fn state(&self, at: &StateKey) -> Result<Option<Value>, StoreError> {
        let found = self.find(at)?;
        Ok(found.map(|(_, stored)| stored.document.value))
    }

    /// Gives `at` the value `value`. One that is `sensitive` never leaves this computer, and neither
    /// does any later value of its key.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotSensitive`] when the key has a value that may leave it, [`StoreError::Limit`]
    /// when the value is too large or its app has too many keys, and otherwise as [`Self::save`].
    pub fn set_state(
        &self,
        at: &StateKey,
        value: Value,
        sensitive: bool,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        check_value(&value)?;
        let place = match self.find(at)? {
            Some((place, _)) if sensitive && place.kind != Kind::Sensitive => {
                return Err(StoreError::NotSensitive);
            }
            Some((place, _)) => place,
            None => {
                self.check_room(at)?;
                let [hidden, synced] = at.places();
                if sensitive { hidden } else { synced }
            }
        };
        self.save(&place, &at.key, value, now)
    }

    /// Removes the value of `at`, if it has one.
    ///
    /// # Errors
    ///
    /// As [`Self::save`].
    pub fn remove_state(&self, at: &StateKey) -> Result<(), StoreError> {
        // Both have one after another computer set a key that is sensitive here.
        for place in at.places() {
            self.remove(&place, &at.key)?;
        }
        Ok(())
    }

    /// Checks that one app does not take the room of the others with the new key `at`.
    fn check_room(&self, at: &StateKey) -> Result<(), StoreError> {
        let Some(app) = at.key.app() else {
            return Ok(());
        };
        let mut own = 1;
        for place in at.places() {
            let entries = entries(&place, &*self.store)?;
            own += entries.keys().filter(|key| key.app() == Some(app)).count();
        }
        Ok(Limit::KeysPerApp.check(own)?)
    }

    /// The document of `at`, and which of its places has it.
    fn find(&self, at: &StateKey) -> Result<Option<(Place, Stored)>, StoreError> {
        for place in at.places() {
            if let Some(stored) = self.store.read(&place, &at.key)? {
                return Ok(Some((place, stored)));
            }
        }
        Ok(None)
    }
}
