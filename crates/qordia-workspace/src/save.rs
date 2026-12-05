//! The desk's own documents, and the rules for changing one.

use std::sync::Arc;
use std::sync::mpsc::SyncSender;

use qordia_core::{Limit, Timestamp};
use qordia_types::state_v1::StateDocument;
use serde_json::Value;

use crate::key::Key;
use crate::place::{Kind, Place, SyncedKind};
use crate::revision::{next_revision, schema_version};
use crate::store::{Etag, Expected, StateStore, StoreError, Stored};
use crate::sync::{check_queue, entries};

/// How often a change starts over when the sync changes the document meanwhile.
const TRIES: usize = 4;

/// Writes `document` as [`StateStore::write`] does, if a new one still fits in `place`.
///
/// # Errors
///
/// As [`StateStore::write`], and [`StoreError::Limit`] when the place is full.
pub fn put(
    store: &dyn StateStore,
    place: &Place,
    key: &Key,
    document: &StateDocument,
    expected: &Expected,
) -> Result<Etag, StoreError> {
    if *expected == Expected::Absent {
        Limit::DocumentsPerPlace.check(entries(place, store)?.len() + 1)?;
    }
    store.write(place, key, document, expected)
}

/// The documents on this computer.
pub struct Documents {
    /// Where they are.
    pub store: Arc<dyn StateStore>,
    /// Names this desk in revisions: a random id.
    pub by: Box<str>,
    /// Hears of each edit that the state service is to have, if there is one.
    pub edited: Option<SyncSender<()>>,
}

impl Documents {
    /// Saves `value` at `key`, over whatever is there.
    ///
    /// # Errors
    ///
    /// [`StoreError::ReadOnly`] for a document of the team, [`StoreError::Newer`] for a workspace that
    /// only a newer runtime can read, [`StoreError::Limit`] when there are too many documents or
    /// unsynced changes, and another [`StoreError`] when the store fails.
    pub fn save(
        &self,
        place: &Place,
        key: &Key,
        value: Value,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        let workspace = place.kind == Kind::Synced(SyncedKind::Workspace);
        let version = schema_version(&value);
        let mut document = StateDocument {
            revision: next_revision(None, now, &self.by),
            value,
        };
        self.change(place, key, |old| {
            let replaced = old.as_ref().map(|old| &old.document);
            if workspace && replaced.is_some_and(|old| schema_version(&old.value) > version) {
                return Err(StoreError::Newer);
            }
            let replaced = replaced.map(|old| &old.revision);
            document.revision = next_revision(replaced, now, &self.by);
            let expected = Expected::from(old.map(|old| old.etag));
            put(&*self.store, place, key, &document, &expected).map(drop)
        })
    }

    /// Removes the document at `key`, if there is one.
    ///
    /// # Errors
    ///
    /// As [`Self::save`].
    pub fn remove(&self, place: &Place, key: &Key) -> Result<(), StoreError> {
        self.change(place, key, |old| match old {
            Some(old) => self.store.remove(place, key, &old.etag),
            None => Ok(()),
        })
    }

    /// Changes the document at `key` with `change`, which gets what is there.
    fn change(
        &self,
        place: &Place,
        key: &Key,
        mut change: impl FnMut(Option<Stored>) -> Result<(), StoreError>,
    ) -> Result<(), StoreError> {
        place.check_writable()?;
        for _ in 0..TRIES {
            let old = self.store.read(place, key)?;
            if self.edited.is_some() {
                check_queue(&*self.store, place, key, old.as_ref().map(|old| &old.etag))?;
            }
            match change(old) {
                Err(StoreError::Stale) => {}
                done => return done.map(|()| self.tell(place)),
            }
        }
        Err(StoreError::Stale)
    }

    fn tell(&self, place: &Place) {
        if let Some(edited) = &self.edited
            && place.synced().is_some()
        {
            let _waits_already = edited.try_send(());
        }
    }
}
