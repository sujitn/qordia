//! A user's layouts: the workspaces they saved, the last session, and which one a desk opens with.

use std::collections::BTreeSet;
use std::iter;

use qordia_core::{CoreError, Timestamp};
use qordia_types::WorkspaceInfo;
use qordia_types::workspace_v1::WorkspaceSnapshot;
use serde_json::Value;

use crate::key::Key;
use crate::place::{Kind, Owner, Place, PlatformId, SyncedKind, UserKey};
use crate::save::Documents;
use crate::snapshot::{fit, open};
use crate::store::StoreError;
use crate::sync::entries;

/// The layouts of one user of a desk.
pub struct Layouts<'a> {
    /// Where they are.
    pub documents: &'a Documents,
    /// The desk.
    pub desk: &'a PlatformId,
    /// The user.
    pub user: UserKey,
}

impl Layouts<'_> {
    /// Saves `snapshot` as the workspace `name`.
    ///
    /// # Errors
    ///
    /// As [`Documents::save`].
    pub fn save(
        &self,
        name: &Key,
        snapshot: WorkspaceSnapshot,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        let place = self.workspaces();
        self.documents.save(&place, name, value(snapshot)?, now)
    }

    /// Saves `snapshot` as the last session.
    ///
    /// # Errors
    ///
    /// As [`Documents::save`].
    pub fn save_session(
        &self,
        snapshot: WorkspaceSnapshot,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        let (place, key) = (self.place(Kind::Session), session_key()?);
        let value = value(snapshot)?;
        // The desk saves it every few seconds, and mostly nothing has changed.
        let old = self.documents.store.read(&place, &key)?;
        if old.is_some_and(|old| old.document.value == value) {
            return Ok(());
        }
        self.documents.save(&place, &key, value, now)
    }

    /// The workspace `name`: the user's, or else the team's.
    ///
    /// # Errors
    ///
    /// [`StoreError`] for one that cannot be read, such as [`StoreError::Newer`].
    pub fn get(&self, name: &Key) -> Result<Option<WorkspaceSnapshot>, StoreError> {
        match self.read(&self.workspaces(), name)? {
            Some(own) => Ok(Some(own)),
            None => self.read(&self.team(), name),
        }
    }

    /// The workspaces that [`Self::get`] finds, in order of their names.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read.
    pub fn list(&self) -> Result<Vec<WorkspaceInfo>, StoreError> {
        let store = &*self.documents.store;
        let own = entries(&self.workspaces(), store)?;
        let team = entries(&self.team(), store)?;
        let default = self.default()?;
        let names: BTreeSet<&Key> = own.keys().chain(team.keys()).collect();
        let infos = names.into_iter().map(|name| WorkspaceInfo {
            name: name.as_str().to_owned(),
            team: !own.contains_key(name),
            default: default.as_ref() == Some(name),
        });
        Ok(infos.collect())
    }

    /// Removes the user's workspace `name`, if there is one.
    ///
    /// # Errors
    ///
    /// As [`Documents::save`].
    pub fn remove(&self, name: &Key) -> Result<(), StoreError> {
        let place = self.workspaces();
        self.documents.remove(&place, name)
    }

    /// Makes `name` the workspace the desk opens with when it has no last session, or none.
    ///
    /// # Errors
    ///
    /// As [`Documents::save`].
    pub fn set_default(&self, name: Option<&Key>, now: Timestamp) -> Result<(), StoreError> {
        let place = self.place(Kind::Synced(SyncedKind::Settings));
        match name {
            Some(name) => {
                let value = Value::from(name.as_str());
                self.documents.save(&place, &default_key()?, value, now)
            }
            None => self.documents.remove(&place, &default_key()?),
        }
    }

    /// What the desk may open with, best first: the last session, the user's default, and the
    /// workspace the desk has for its `team`, each if it has a window. `failed` hears of those that
    /// cannot be read.
    pub fn choices(
        &self,
        team: Option<&Key>,
        mut failed: impl FnMut(StoreError),
    ) -> impl Iterator<Item = WorkspaceSnapshot> {
        let team = move || team.map_or(Ok(None), |name| self.read(&self.team(), name));
        let found = iter::once_with(|| self.session());
        let found = found.chain(iter::once_with(|| self.chosen()));
        let found = found.chain(iter::once_with(team));
        let found = found.filter_map(move |read| read.map_err(&mut failed).ok().flatten());
        found.filter(has_windows)
    }

    /// Whether the desk has a last session to open with.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read.
    pub fn has_session(&self) -> Result<bool, StoreError> {
        Ok(self.session()?.as_ref().is_some_and(has_windows))
    }

    fn session(&self) -> Result<Option<WorkspaceSnapshot>, StoreError> {
        self.read(&self.place(Kind::Session), &session_key()?)
    }

    /// The user's default workspace.
    fn chosen(&self) -> Result<Option<WorkspaceSnapshot>, StoreError> {
        self.default()?.map_or(Ok(None), |name| self.get(&name))
    }

    fn default(&self) -> Result<Option<Key>, StoreError> {
        let place = self.place(Kind::Synced(SyncedKind::Settings));
        let stored = self.documents.store.read(&place, &default_key()?)?;
        let name = stored.map(|stored| stored.document.value);
        name.as_ref()
            .and_then(Value::as_str)
            .map(Key::stored)
            .transpose()
    }

    fn read(&self, place: &Place, key: &Key) -> Result<Option<WorkspaceSnapshot>, StoreError> {
        let stored = self.documents.store.read(place, key)?;
        stored.map(|stored| open(stored.document.value)).transpose()
    }

    /// Where the user's own documents of `kind` are.
    fn place(&self, kind: Kind) -> Place {
        Place {
            desk: self.desk.clone(),
            owner: Owner::User(self.user.clone()),
            kind,
        }
    }

    /// Where the user's workspaces are.
    fn workspaces(&self) -> Place {
        self.place(Kind::Synced(SyncedKind::Workspace))
    }

    /// Where the team's workspaces are.
    fn team(&self) -> Place {
        Place {
            owner: Owner::Team,
            ..self.workspaces()
        }
    }
}

fn has_windows(snapshot: &WorkspaceSnapshot) -> bool {
    !snapshot.windows.is_empty()
}

fn value(snapshot: WorkspaceSnapshot) -> Result<Value, StoreError> {
    let value = serde_json::to_value(fit(snapshot)?);
    value.map_err(|error| StoreError::Invalid(error.to_string()))
}

fn session_key() -> Result<Key, CoreError> {
    Key::parse("session")
}

fn default_key() -> Result<Key, CoreError> {
    Key::parse("defaultWorkspace")
}
