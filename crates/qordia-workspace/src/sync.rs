//! Keeping a place in the desk's own store and in the state service the same.
//!
//! After each sync, the desk keeps a mark for each document: the etags it has here and there. What
//! differs from its mark has changed since, and a missing document with a mark was removed. So the
//! marks are the queue of changes to send.
//!
//! Without its mark, a document is only compared. But one removed here before the mark of its first
//! sync was written comes back.

use core::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use qordia_core::{CoreError, Limit};
use qordia_types::state_v1::{Revision, StateDocument};
use serde::{Deserialize, Serialize};

use crate::place::{Key, Owner, Place};
use crate::revision::newer;
use crate::store::{Etag, Expected, StateStore, StoreError, Stored};

/// The marks of one place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Marks {
    /// The id of the state service they are about.
    service: Box<str>,
    documents: BTreeMap<Key, Mark>,
}

/// The etags a document had on both sides when they were last the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
    here: Etag,
    there: Etag,
}

impl Marks {
    /// Whether the document at `key`, which now has the etag `ours`, has changed here.
    fn edited(&self, key: &Key, ours: Option<&Etag>) -> bool {
        ours != self.documents.get(key).map(|mark| &mark.here)
    }
}

/// What a sync of one place did.
#[derive(Debug, Default)]
pub struct Report {
    /// The documents that changed here.
    pub changed: Vec<Key>,
    /// The documents that did not sync, and why.
    pub refused: Vec<(Key, StoreError)>,
    /// Whether documents changed meanwhile, so another sync is due at once.
    pub again: bool,
    /// Why the sync stopped early, such as without a network.
    pub stopped: Option<StoreError>,
}

/// Makes the documents of `place` the same in `here`, the desk's own store, and `there`, the state
/// service with the id `service`. Of two changes, the newer one wins, and a removal loses to a change
/// it did not know of. The team's documents are always as the service has them.
///
/// A service with another id than last time has none of the documents that are here, so it gets them
/// all.
pub fn sync(place: &Place, here: &dyn StateStore, there: &dyn StateStore, service: &str) -> Report {
    let mut report = Report::default();
    report.stopped = run(place, here, there, service, &mut report).err();
    report
}

fn run(
    place: &Place,
    here: &dyn StateStore,
    there: &dyn StateStore,
    service: &str,
    report: &mut Report,
) -> Result<(), StoreError> {
    let Some(marks_place) = place.marks() else {
        return Ok(());
    };
    let (before, etag) = read_marks(&marks_place, here)?;
    let mut marks = before.clone();
    if *marks.service != *service {
        marks = Marks {
            service: service.into(),
            ..Marks::default()
        };
    }
    let (ours, theirs) = (entries(place, here)?, entries(place, there)?);
    let keys = ours.keys().chain(theirs.keys());
    let keys: BTreeSet<Key> = keys.chain(marks.documents.keys()).cloned().collect();
    let mut pass = Pass {
        place,
        here,
        there,
        marks,
        report,
    };
    let mut stopped = Ok(());
    for key in &keys {
        match pass.document(key, ours.get(key), theirs.get(key)) {
            Ok(()) => {}
            Err(StoreError::Stale) => pass.report.again = true,
            Err(error @ (StoreError::Unavailable(_) | StoreError::Unauthenticated(_))) => {
                stopped = Err(error);
                break;
            }
            Err(error) => pass.report.refused.push((key.clone(), error)),
        }
    }
    if pass.marks == before {
        return stopped;
    }
    stopped.and(write_marks(&marks_place, here, &pass.marks, etag))
}

/// Checks that a change to the document at `key`, which now has the etag `ours`, fits among the
/// changes that wait for the state service.
pub(crate) fn check_queue(
    here: &dyn StateStore,
    place: &Place,
    key: &Key,
    ours: Option<&Etag>,
) -> Result<(), StoreError> {
    let Some(marks_place) = place.marks() else {
        return Ok(());
    };
    let (marks, _) = read_marks(&marks_place, here)?;
    if marks.edited(key, ours) {
        return Ok(());
    }
    let ours = entries(place, here)?;
    let keys: BTreeSet<&Key> = ours.keys().chain(marks.documents.keys()).collect();
    let waiting = keys
        .into_iter()
        .filter(|key| marks.edited(key, ours.get(key)));
    Ok(Limit::UnsyncedDocuments.check(waiting.count() + 1)?)
}

struct Pass<'a> {
    place: &'a Place,
    here: &'a dyn StateStore,
    there: &'a dyn StateStore,
    marks: Marks,
    report: &'a mut Report,
}

impl Pass<'_> {
    fn document(
        &mut self,
        key: &Key,
        ours: Option<&Etag>,
        theirs: Option<&Etag>,
    ) -> Result<(), StoreError> {
        let edited = self.marks.edited(key, ours);
        let moved = theirs != self.marks.documents.get(key).map(|mark| &mark.there);
        let team = self.place.owner == Owner::Team;
        match (ours, theirs) {
            _ if !edited && !moved => Ok(()),
            (Some(_), Some(_)) if moved && !team => self.compare(key),
            (Some(_), _) if edited && !team => self.push(key, theirs),
            (None, Some(theirs)) if !moved && !team => self.remove_there(key, theirs),
            (_, Some(_)) => self.take(key, ours),
            (Some(ours), None) => self.remove_here(key, ours),
            (None, None) => {
                self.marks.documents.remove(key);
                Ok(())
            }
        }
    }

    /// Keeps the newer document on both sides. After the state service went back to a backup, that
    /// is the one here, even if it has not changed.
    fn compare(&mut self, key: &Key) -> Result<(), StoreError> {
        let ours = read(self.here, self.place, key)?;
        let theirs = read(self.there, self.place, key)?;
        if ours.document == theirs.document {
            self.mark(key, ours.etag, theirs.etag);
            return Ok(());
        }
        if newer(self.place.kind, &ours.document, &theirs.document) == Ordering::Greater {
            self.send(key, ours, &Expected::Is(theirs.etag))
        } else {
            self.keep(key, theirs, &Expected::Is(ours.etag))
        }
    }

    /// Takes the state service's document.
    fn take(&mut self, key: &Key, ours: Option<&Etag>) -> Result<(), StoreError> {
        let theirs = read(self.there, self.place, key)?;
        self.keep(key, theirs, &Expected::from(ours.cloned()))
    }

    /// Gives the state service this desk's document.
    fn push(&mut self, key: &Key, theirs: Option<&Etag>) -> Result<(), StoreError> {
        let ours = read(self.here, self.place, key)?;
        self.send(key, ours, &Expected::from(theirs.cloned()))
    }

    fn remove_here(&mut self, key: &Key, ours: &Etag) -> Result<(), StoreError> {
        self.here.remove(self.place, key, ours)?;
        self.marks.documents.remove(key);
        self.report.changed.push(key.clone());
        Ok(())
    }

    fn remove_there(&mut self, key: &Key, theirs: &Etag) -> Result<(), StoreError> {
        self.there.remove(self.place, key, theirs)?;
        self.marks.documents.remove(key);
        Ok(())
    }

    fn keep(&mut self, key: &Key, theirs: Stored, expected: &Expected) -> Result<(), StoreError> {
        let Stored { document, etag } = theirs;
        let ours = self.here.write(self.place, key, &document, expected)?;
        self.mark(key, ours, etag);
        self.report.changed.push(key.clone());
        Ok(())
    }

    fn send(&mut self, key: &Key, ours: Stored, expected: &Expected) -> Result<(), StoreError> {
        let Stored { document, etag } = ours;
        let theirs = self.there.write(self.place, key, &document, expected)?;
        self.mark(key, etag, theirs);
        Ok(())
    }

    fn mark(&mut self, key: &Key, here: Etag, there: Etag) {
        let mark = Mark { here, there };
        self.marks.documents.insert(key.clone(), mark);
    }
}

/// A document that was in a list. If it has changed since, the next sync looks again.
fn read(store: &dyn StateStore, place: &Place, key: &Key) -> Result<Stored, StoreError> {
    store.read(place, key)?.ok_or(StoreError::Stale)
}

/// Every document in `place`, with its etag.
pub(crate) fn entries(
    place: &Place,
    store: &dyn StateStore,
) -> Result<BTreeMap<Key, Etag>, StoreError> {
    let mut all = BTreeMap::new();
    let mut after = None;
    // Each page has at least one document.
    for _ in 0..Limit::DocumentsPerPlace.max() {
        let page = store.list(place, after.as_ref())?;
        all.extend(page.entries);
        match page.next {
            Some(next) => after = Some(next),
            None => return Ok(all),
        }
    }
    Err(StoreError::Invalid(
        "a list of documents has no end".to_owned(),
    ))
}

fn marks_key() -> Result<Key, CoreError> {
    Key::parse("marks")
}

/// The marks in `place`, and the etag of the document that holds them. Marks nobody can read are
/// none at all, so the next sync compares every document again.
fn read_marks(place: &Place, here: &dyn StateStore) -> Result<(Marks, Option<Etag>), StoreError> {
    let Some(stored) = here.read(place, &marks_key()?)? else {
        return Ok((Marks::default(), None));
    };
    let marks = serde_json::from_value(stored.document.value).unwrap_or_default();
    Ok((marks, Some(stored.etag)))
}

fn write_marks(
    place: &Place,
    here: &dyn StateStore,
    marks: &Marks,
    expected: Option<Etag>,
) -> Result<(), StoreError> {
    let value = serde_json::to_value(marks).map_err(|e| StoreError::Invalid(e.to_string()))?;
    let document = StateDocument {
        // Nobody compares the revisions of marks.
        revision: Revision {
            at: 0,
            by: String::new(),
        },
        value,
    };
    let key = marks_key()?;
    here.write(place, &key, &document, &Expected::from(expected))?;
    Ok(())
}
