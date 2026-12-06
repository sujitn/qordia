//! The values users give modules' settings: where each is kept. The module's manifest says which
//! settings it has and which values they take.

use qordia_core::{AppKey, CoreError, Limit, Timestamp};
use serde_json::Value;

use crate::key::Key;
use crate::place::{Kind, Owner, Place, PlatformId, SyncedKind, UserKey};
use crate::save::Documents;
use crate::store::{StoreError, check_value};

// Every setting a module may declare has a key for the user's value.
const _: () = assert!(
    "module/".len() + Limit::AppKeyLength.max() + "/".len() + Limit::SettingNameLength.max()
        <= Limit::DocumentKeyBytes.max()
);

/// A module's setting for one user: the place and the key of its document, among the user's other
/// settings, which sync with the state service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingKey {
    place: Place,
    key: Key,
}

impl SettingKey {
    /// The setting `name` of the module whose key is `module`, for `user` of the desk.
    ///
    /// # Errors
    ///
    /// [`CoreError`] for a name that is no key.
    pub fn new(
        desk: PlatformId,
        user: UserKey,
        module: &AppKey,
        name: &str,
    ) -> Result<Self, CoreError> {
        let kind = Kind::Synced(SyncedKind::Settings);
        let place = Place {
            desk,
            owner: Owner::User(user),
            kind,
        };
        let key = Key::of_module_setting(module, name)?;
        Ok(Self { place, key })
    }

    /// The setting whose document is `key` in `place`, if it is a user's setting of a module.
    #[must_use]
    pub fn at(place: Place, key: Key) -> Option<Self> {
        let is_setting = place.kind == Kind::Synced(SyncedKind::Settings)
            && matches!(place.owner, Owner::User(_))
            && key.module_setting().is_some();
        is_setting.then_some(Self { place, key })
    }

    /// The user whose it is.
    #[must_use]
    pub const fn owner(&self) -> &Owner {
        &self.place.owner
    }

    /// The key of its module, and its name.
    #[must_use]
    pub fn name(&self) -> (&str, &str) {
        debug_assert!(
            self.key.module_setting().is_some(),
            "made only for a module"
        );
        self.key.module_setting().unwrap_or_default()
    }
}

impl Documents {
    /// The user's value of `at`, if they gave it one.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read.
    pub fn setting(&self, at: &SettingKey) -> Result<Option<Value>, StoreError> {
        let stored = self.store.read(&at.place, &at.key)?;
        Ok(stored.map(|stored| stored.document.value))
    }

    /// Gives `at` the user's `value`, or with `None` none, so that the desk's applies again.
    ///
    /// # Errors
    ///
    /// [`StoreError::Limit`] when the value is too large, and otherwise as [`Self::save`].
    pub fn set_setting(
        &self,
        at: &SettingKey,
        value: Option<Value>,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        let Some(value) = value else {
            return self.remove(&at.place, &at.key);
        };
        check_value(&value)?;
        self.save(&at.place, &at.key, value, now)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use qordia_core::AppId;
    use serde_json::json;

    use super::*;
    use crate::fakes::MemoryStore;

    fn setting(user: &str, name: &str) -> SettingKey {
        let module = AppKey::of(&AppId::parse("acme.toasts").unwrap()).unwrap();
        let desk = PlatformId::parse("trading").unwrap();
        let user = UserKey::of("https://login.example", user);
        SettingKey::new(desk, user, &module, name).unwrap()
    }

    #[test]
    fn a_users_value_is_kept_until_they_take_it_back() {
        let documents = Documents {
            store: Arc::new(MemoryStore::new()),
            by: "a".into(),
            edited: None,
        };
        let (alice, bob) = (setting("alice", "seconds"), setting("bob", "seconds"));
        assert_eq!(documents.setting(&alice), Ok(None));
        documents
            .set_setting(&alice, Some(json!(8)), Timestamp::EPOCH)
            .unwrap();
        assert_eq!(documents.setting(&alice), Ok(Some(json!(8))));
        assert_eq!(documents.setting(&bob), Ok(None), "each user has their own");
        documents
            .set_setting(&alice, None, Timestamp::EPOCH)
            .unwrap();
        assert_eq!(documents.setting(&alice), Ok(None));
        let large = json!("x".repeat(Limit::StateBytes.max()));
        assert!(
            documents
                .set_setting(&alice, Some(large), Timestamp::EPOCH)
                .is_err()
        );
    }

    #[test]
    fn only_a_users_module_settings_are_settings() {
        let at = setting("alice", "seconds");
        assert_eq!(at.name(), ("acme-toasts", "seconds"));
        assert_eq!(
            SettingKey::at(at.place.clone(), at.key.clone()),
            Some(at.clone())
        );
        let default = Key::parse("defaultWorkspace").unwrap();
        assert_eq!(SettingKey::at(at.place.clone(), default), None);
        let team = Place {
            owner: Owner::Team,
            ..at.place.clone()
        };
        assert_eq!(SettingKey::at(team, at.key), None);
    }
}
