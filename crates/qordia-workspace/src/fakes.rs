//! A store in memory, and the tests every store passes.

use std::collections::BTreeMap;
use std::sync::Mutex;

use qordia_core::{Limit, lock};
use qordia_types::state_v1::{Revision, StateDocument};
use serde_json::json;

use crate::key::Key;
use crate::place::{Kind, Owner, Place, PlatformId, SyncedKind, UserKey};
use crate::store::{Etag, Expected, Page, StateStore, StoreError, Stored, encode};

/// A store whose documents last as long as it does.
#[derive(Debug, Default)]
pub struct MemoryStore(Mutex<Memory>);

#[derive(Debug, Default)]
struct Memory {
    /// The documents, by the name of their place and their key.
    documents: BTreeMap<(String, Key), Stored>,
    /// How many versions of documents there have been.
    versions: u64,
}

impl MemoryStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl StateStore for MemoryStore {
    fn read(&self, place: &Place, key: &Key) -> Result<Option<Stored>, StoreError> {
        let memory = lock(&self.0);
        Ok(memory.documents.get(&at(place, key)).cloned())
    }

    fn write(
        &self,
        place: &Place,
        key: &Key,
        document: &StateDocument,
        expected: &Expected,
    ) -> Result<Etag, StoreError> {
        encode(document)?;
        let mut memory = lock(&self.0);
        check(memory.documents.get(&at(place, key)), expected)?;
        memory.versions += 1;
        let etag = Etag(memory.versions.to_string().into());
        let stored = Stored {
            document: document.clone(),
            etag: etag.clone(),
        };
        memory.documents.insert(at(place, key), stored);
        Ok(etag)
    }

    fn remove(&self, place: &Place, key: &Key, expected: &Etag) -> Result<(), StoreError> {
        let mut memory = lock(&self.0);
        let at = at(place, key);
        check(memory.documents.get(&at), &Expected::Is(expected.clone()))?;
        memory.documents.remove(&at);
        Ok(())
    }

    fn list(&self, place: &Place, after: Option<&Key>) -> Result<Page, StoreError> {
        let memory = lock(&self.0);
        let place = place.to_string();
        let entries = memory
            .documents
            .iter()
            .filter(|((at, key), _)| *at == place && after.is_none_or(|after| key > after))
            .map(|((_, key), stored)| (key.clone(), stored.etag.clone()));
        Ok(Page::cut(entries.collect()))
    }
}

fn at(place: &Place, key: &Key) -> (String, Key) {
    (place.to_string(), key.clone())
}

/// Checks that what is there is as `expected`.
fn check(there: Option<&Stored>, expected: &Expected) -> Result<(), StoreError> {
    if Expected::from(there.map(|stored| stored.etag.clone())) == *expected {
        return Ok(());
    }
    Err(StoreError::Stale)
}

/// Every test a store must pass, on documents of `desk`, which is new to `store`.
///
/// # Errors
///
/// When the store fails where it should not.
///
/// # Panics
///
/// When the store does not do what [`StateStore`] asks.
pub fn check_store(store: &dyn StateStore, desk: &PlatformId) -> Result<(), StoreError> {
    check_versions(store, &place(desk, SyncedKind::Workspace))?;
    let key = Key::parse("a key")?;
    let state = place(desk, SyncedKind::State);
    assert_eq!(store.read(&state, &key)?, None, "places are apart");
    check_pages(store, &state)
}

/// What `store` has in `place`, by key.
///
/// # Errors
///
/// When the store fails.
pub fn documents(
    store: &dyn StateStore,
    place: &Place,
) -> Result<Vec<(Key, StateDocument)>, StoreError> {
    let entries = store.list(place, None)?.entries.into_iter();
    let found = entries.filter_map(|(key, _)| {
        let stored = store.read(place, &key).transpose()?;
        Some(stored.map(|stored| (key, stored.document)))
    });
    found.collect()
}

/// Alice's documents of one kind.
#[must_use]
pub fn place(desk: &PlatformId, kind: SyncedKind) -> Place {
    Place {
        desk: desk.clone(),
        owner: Owner::User(UserKey::of("https://login.example", "alice")),
        kind: Kind::Synced(kind),
    }
}

/// A document with `n` in it.
#[must_use]
pub fn document(n: u64) -> StateDocument {
    StateDocument {
        revision: Revision {
            at: 1,
            by: "a".to_owned(),
        },
        value: json!({ "n": n, "ü\0": [1.5, null] }),
    }
}

/// Only who knows the current version of a document replaces or removes it.
fn check_versions(store: &dyn StateStore, place: &Place) -> Result<(), StoreError> {
    let key = Key::parse("a key")?;
    let stale = |result: Result<Etag, StoreError>| assert_eq!(result, Err(StoreError::Stale));
    assert_eq!(store.read(place, &key)?, None);
    let unknown = Expected::Is(Etag("1".into()));
    stale(store.write(place, &key, &document(0), &unknown));
    let first = store.write(place, &key, &document(1), &Expected::Absent)?;
    stale(store.write(place, &key, &document(2), &Expected::Absent));
    let is_first = Expected::Is(first.clone());
    let second = store.write(place, &key, &document(3), &is_first)?;
    stale(store.write(place, &key, &document(4), &is_first));
    let read = store.read(place, &key)?;
    let expected = Stored {
        document: document(3),
        etag: second.clone(),
    };
    assert_eq!(read, Some(expected));

    assert_eq!(store.remove(place, &key, &first), Err(StoreError::Stale));
    store.remove(place, &key, &second)?;
    assert_eq!(store.read(place, &key)?, None);
    // An old etag must not match a new document.
    let third = store.write(place, &key, &document(5), &Expected::Absent)?;
    assert!(third != first && third != second);

    let huge = StateDocument {
        value: json!("x".repeat(Limit::DocumentBytes.max())),
        ..document(6)
    };
    let deep = StateDocument {
        value: (0..Limit::DocumentDepth.max()).fold(json!([]), |value, _| json!([value])),
        ..document(7)
    };
    for refused in [huge, deep] {
        let refused = store.write(place, &key, &refused, &Expected::Is(third.clone()));
        assert!(matches!(refused, Err(StoreError::Limit(_))));
    }
    Ok(())
}

/// Keys come in byte order, a page at a time.
fn check_pages(store: &dyn StateStore, place: &Place) -> Result<(), StoreError> {
    let names = ["z", "é", "B", "a"].map(str::to_owned);
    let full = Limit::DocumentsPerPage.max();
    let mut names: Vec<String> = names
        .into_iter()
        .chain((0..full).map(|n| format!("k{n}")))
        .collect();
    for name in &names {
        store.write(place, &Key::parse(name)?, &document(0), &Expected::Absent)?;
    }
    names.sort();
    let page = store.list(place, None)?;
    assert_eq!((page.entries.len(), page.next.is_some()), (full, true));
    let rest = store.list(place, page.next.as_ref())?;
    assert_eq!(rest.next, None);
    let keys = page.entries.iter().chain(&rest.entries);
    let keys: Vec<&str> = keys.map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, names);
    let (key, etag) = page.entries.first().ok_or(StoreError::Stale)?;
    let stored = store.read(place, key)?;
    assert_eq!(stored.map(|stored| stored.etag).as_ref(), Some(etag));
    Ok(())
}
