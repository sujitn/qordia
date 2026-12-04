//! Desks that share a state service, with changes made apart and syncs that break off.
#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use proptest::prelude::*;
use qordia_core::{Limit, Timestamp};
use qordia_types::state_v1::StateDocument;
use qordia_workspace::fakes::{MemoryStore, check_store, document, place};
use qordia_workspace::{
    Documents, Etag, Expected, Key, Owner, Page, Place, PlatformId, Report, StateStore, StoreError,
    Stored, SyncedKind, sync,
};
use serde_json::json;

/// The state of one user.
fn state() -> Place {
    place(&PlatformId::parse("trading").unwrap(), SyncedKind::State)
}

/// A state service that breaks down after some more calls.
struct Service {
    store: MemoryStore,
    left: AtomicUsize,
}

impl Service {
    fn new() -> Self {
        Self {
            store: MemoryStore::new(),
            left: AtomicUsize::new(usize::MAX),
        }
    }

    fn call(&self) -> Result<(), StoreError> {
        let left = self.left.load(Ordering::Relaxed);
        let left = left.checked_sub(1);
        let left = left.ok_or_else(|| StoreError::Unavailable("no network".to_owned()))?;
        self.left.store(left, Ordering::Relaxed);
        Ok(())
    }
}

impl StateStore for Service {
    fn read(&self, place: &Place, key: &Key) -> Result<Option<Stored>, StoreError> {
        self.call()?;
        self.store.read(place, key)
    }

    fn write(
        &self,
        place: &Place,
        key: &Key,
        document: &StateDocument,
        expected: &Expected,
    ) -> Result<Etag, StoreError> {
        self.call()?;
        let written = self.store.write(place, key, document, expected);
        // The answer gets lost, which looks the same to the desk.
        self.call()?;
        written
    }

    fn remove(&self, place: &Place, key: &Key, expected: &Etag) -> Result<(), StoreError> {
        self.call()?;
        let removed = self.store.remove(place, key, expected);
        self.call()?;
        removed
    }

    fn list(&self, place: &Place, after: Option<&Key>) -> Result<Page, StoreError> {
        self.call()?;
        let mut entries = self.store.list(place, after)?.entries;
        // A service may send as little as one document at a time.
        let more = entries.len() > 1;
        entries.truncate(1);
        let next = entries.last().filter(|_| more).map(|(key, _)| key.clone());
        Ok(Page { entries, next })
    }
}

/// A desk of one user on one machine.
struct Desk {
    documents: Documents,
    /// How far its clock is ahead.
    skew: u64,
}

impl Desk {
    fn new(machine: &str, skew: u64) -> Self {
        Self {
            documents: Documents {
                store: Arc::new(MemoryStore::new()),
                machine: machine.into(),
                synced: true,
            },
            skew,
        }
    }

    fn try_save(&self, key: &str, value: u64, now: u64) -> Result<(), StoreError> {
        let now = Timestamp::from_millis(now + self.skew);
        let key = Key::parse(key).unwrap();
        self.documents.save(&state(), &key, json!(value), now)
    }

    fn save(&self, key: &str, value: u64, now: u64) -> StateDocument {
        self.try_save(key, value, now).unwrap();
        let saved = self.store().read(&state(), &Key::parse(key).unwrap());
        saved.unwrap().unwrap().document
    }

    fn remove(&self, key: &str) {
        self.documents
            .remove(&state(), &Key::parse(key).unwrap())
            .unwrap();
    }

    fn sync(&self, service: &Service) -> Report {
        sync(&state(), self.store(), service, "one")
    }

    fn store(&self) -> &dyn StateStore {
        &*self.documents.store
    }
}

/// What `store` has, by key.
fn documents(store: &dyn StateStore) -> Vec<(Key, StateDocument)> {
    let place = state();
    let keys = store.list(&place, None).unwrap().entries;
    let document = |key: Key| {
        let stored = store.read(&place, &key).unwrap().unwrap();
        (key, stored.document)
    };
    keys.into_iter().map(|(key, _)| document(key)).collect()
}

#[derive(Clone, Debug)]
enum Step {
    Save(usize, usize, u64),
    Remove(usize, usize),
    Sync(usize),
    /// The service breaks down after this many more calls, and then works again.
    Outage(usize),
}

/// Steps where removals weigh `removals`.
fn steps(removals: u32) -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        3 => (0usize..3, 0usize..3, any::<u64>()).prop_map(|(desk, key, value)| Step::Save(desk, key, value)),
        removals => (0usize..3, 0usize..3).prop_map(|(desk, key)| Step::Remove(desk, key)),
        3 => (0usize..3).prop_map(Step::Sync),
        1 => (0usize..12).prop_map(Step::Outage),
    ];
    prop::collection::vec(step, 1..40)
}

/// Every save, by key.
type Saves = Vec<(Key, StateDocument)>;

fn run(desks: &[Desk], service: &Service, steps: &[Step]) -> Saves {
    let mut saves = Vec::new();
    for (time, step) in (0u64..).zip(steps) {
        match step {
            Step::Save(desk, key, value) => {
                let key = format!("key {key}");
                let document = desks[*desk].save(&key, *value, time * 10);
                saves.push((Key::parse(&key).unwrap(), document));
            }
            Step::Remove(desk, key) => desks[*desk].remove(&format!("key {key}")),
            Step::Sync(desk) => drop(desks[*desk].sync(service)),
            Step::Outage(calls) => service.left.store(*calls, Ordering::Relaxed),
        }
    }
    service.left.store(usize::MAX, Ordering::Relaxed);
    // Each round, a desk that was behind passes on what it has.
    for _ in 0..6 {
        for desk in desks {
            desk.sync(service);
        }
    }
    saves
}

fn desks([a, b, c]: [u64; 3]) -> [Desk; 3] {
    [Desk::new("a", a), Desk::new("b", b), Desk::new("c", c)]
}

proptest! {
    /// Desks that sync in any order, with syncs cut off anywhere, end up with the same documents
    /// as the service.
    #[test]
    fn desks_end_up_the_same(steps in steps(1), skews in prop::array::uniform3(0u64..100_000)) {
        let (desks, service) = (desks(skews), Service::new());
        run(&desks, &service, &steps);
        let there = documents(&service.store);
        for desk in &desks {
            prop_assert_eq!(&documents(desk.store()), &there);
        }
    }

    /// Without removals, the newest save wins, whichever desk made it.
    #[test]
    fn the_newest_save_wins(steps in steps(0), skews in prop::array::uniform3(0u64..100_000)) {
        let (desks, service) = (desks(skews), Service::new());
        let saves = run(&desks, &service, &steps);
        let mut newest = BTreeMap::new();
        for (key, saved) in saves {
            let kept = newest.entry(key).or_insert_with(|| saved.clone());
            let order = |d: &StateDocument| (d.revision.at, d.revision.by.clone());
            if order(&saved) > order(kept) {
                *kept = saved;
            }
        }
        let newest: Vec<(Key, StateDocument)> = newest.into_iter().collect();
        prop_assert_eq!(documents(&service.store), newest);
    }
}

/// A service with one document, the desk that saved it, and one that has not synced yet.
fn one_layout() -> (Service, Desk, Desk) {
    let service = Service::new();
    let first = Desk::new("a", 0);
    first.save("layout", 1, 0);
    first.sync(&service);
    (service, first, Desk::new("b", 0))
}

#[test]
fn a_change_beats_a_removal_it_did_not_know_of() {
    for editor_syncs_first in [true, false] {
        let (service, editor, remover) = one_layout();
        remover.sync(&service);
        editor.save("layout", 2, 10);
        remover.remove("layout");
        let mut desks = [&editor, &remover];
        if !editor_syncs_first {
            desks.reverse();
        }
        for desk in desks.into_iter().cycle().take(6) {
            desk.sync(&service);
        }
        for desk in [&editor, &remover] {
            let documents = documents(desk.store());
            assert_eq!(documents.len(), 1);
            assert_eq!(documents[0].1.value, json!(2));
        }
    }
}

#[test]
fn a_removal_both_sides_know_of_stays() {
    let (service, first, second) = one_layout();
    second.sync(&service);
    second.remove("layout");
    second.sync(&service);
    first.sync(&service);
    second.sync(&service);
    assert_eq!(documents(first.store()), []);
    assert_eq!(documents(&service.store), []);
}

#[test]
fn a_service_that_lost_its_documents_gets_them_again() {
    let (_, desk, _) = one_layout();
    let empty = Service::new();
    sync(&state(), desk.store(), &empty, "two");
    assert_eq!(documents(&empty.store), documents(desk.store()));
    assert_eq!(documents(desk.store()).len(), 1);
}

#[test]
fn a_service_that_went_back_to_a_backup_gets_newer_documents_again() {
    let (service, desk, _) = one_layout();
    let backup = documents(&service.store);
    let newer = desk.save("layout", 2, 10);
    desk.sync(&service);
    let (key, old) = &backup[0];
    let etag = service.store.read(&state(), key).unwrap().unwrap().etag;
    let store = &service.store;
    store
        .write(&state(), key, old, &Expected::Is(etag))
        .unwrap();
    desk.sync(&service);
    assert_eq!(documents(store), [(key.clone(), newer.clone())]);
    assert_eq!(documents(desk.store()), [(key.clone(), newer)]);
}

#[test]
fn a_desk_always_takes_the_teams_documents() {
    let (service, desk) = (Service::new(), Desk::new("a", 0));
    let team = Place {
        owner: Owner::Team,
        ..state()
    };
    let key = Key::parse("layout").unwrap();
    let saved = desk.documents.save(&team, &key, json!(1), Timestamp::EPOCH);
    assert!(matches!(saved, Err(StoreError::Denied(_))));
    // What a crash leaves: the document, newer than the service's, without its mark.
    let mut newer = document(1);
    newer.revision.at = 10;
    desk.store()
        .write(&team, &key, &newer, &Expected::Absent)
        .unwrap();
    let theirs = document(2);
    let etag = service
        .store
        .write(&team, &key, &theirs, &Expected::Absent)
        .unwrap();
    sync(&team, desk.store(), &service, "one");
    assert_eq!(
        desk.store().read(&team, &key).unwrap().unwrap().document,
        theirs
    );
    service.store.remove(&team, &key, &etag).unwrap();
    sync(&team, desk.store(), &service, "one");
    assert_eq!(desk.store().read(&team, &key).unwrap(), None);
}

#[test]
fn a_sync_says_what_it_changed_and_why_it_stopped() {
    let (service, first, second) = one_layout();
    let report = second.sync(&service);
    assert_eq!(report.changed, [Key::parse("layout").unwrap()]);
    assert_eq!(report.stopped, None);
    service.left.store(0, Ordering::Relaxed);
    let stopped = second.sync(&service).stopped;
    assert!(matches!(stopped, Some(StoreError::Unavailable(_))));
    let machine = Place {
        owner: Owner::Machine,
        ..state()
    };
    let report = sync(&machine, first.store(), &service, "one");
    assert!(report.stopped.is_none(), "nothing of this computer syncs");
}

#[test]
#[cfg_attr(miri, ignore = "256 saves, slow under Miri; the test step runs it")]
fn a_full_queue_takes_only_documents_that_wait_already() {
    let mut desk = Desk::new("a", 0);
    let max = Limit::UnsyncedDocuments.max();
    for n in 0..max {
        desk.save(&format!("key {n}"), 0, 0);
    }
    let full = |saved| assert!(matches!(saved, Err(StoreError::Limit(_))));
    full(desk.try_save("one more", 0, 0));
    desk.save("key 0", 1, 0);
    desk.remove("key 1");
    desk.save("key 1", 1, 0);
    let service = Service::new();
    desk.sync(&service);
    // Removals wait too.
    for n in 0..max {
        desk.remove(&format!("key {n}"));
    }
    full(desk.try_save("one more", 0, 0));
    desk.documents.synced = false;
    desk.save("one more", 0, 0);
}

#[test]
#[cfg_attr(miri, ignore = "1024 saves, slow under Miri; the test step runs it")]
fn a_place_holds_only_so_many_documents() {
    let mut desk = Desk::new("a", 0);
    desk.documents.synced = false;
    for n in 0..Limit::DocumentsPerPlace.max() {
        desk.save(&format!("key {n}"), 0, 0);
    }
    let full = desk.try_save("one more", 0, 0);
    assert!(matches!(full, Err(StoreError::Limit(_))));
    desk.save("key 1", 1, 0);
}

#[test]
fn a_desk_does_not_save_over_a_workspace_it_cannot_read() {
    let desk = Desk::new("a", 0);
    let layouts = place(
        &PlatformId::parse("trading").unwrap(),
        SyncedKind::Workspace,
    );
    let key = Key::parse("Morning").unwrap();
    let save = |version: i64| {
        let value = json!({ "schemaVersion": version });
        desk.documents.save(&layouts, &key, value, Timestamp::EPOCH)
    };
    save(1).unwrap();
    save(2).unwrap();
    assert_eq!(save(1), Err(StoreError::Newer));
}

#[test]
#[cfg_attr(miri, ignore = "writes 4 MiB, slow under Miri; the test step runs it")]
fn a_store_in_memory_is_a_store() {
    let desk = PlatformId::parse("trading").unwrap();
    check_store(&MemoryStore::new(), &desk).unwrap();
}
