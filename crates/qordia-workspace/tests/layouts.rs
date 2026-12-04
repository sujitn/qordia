//! Workspaces, the last session, and which one a desk opens with.
#![cfg(test)]

use std::sync::Arc;
use std::sync::mpsc::sync_channel;

use qordia_core::Timestamp;
use qordia_types::workspace_v1::WorkspaceSnapshot;
use qordia_workspace::fakes::{MemoryStore, document};
use qordia_workspace::{
    Documents, Expected, Key, Kind, Layouts, Owner, Place, PlatformId, StoreError, SyncedKind,
    UserKey,
};
use serde_json::{Value, json};

const NOW: Timestamp = Timestamp::EPOCH;

struct Desk {
    documents: Documents,
    desk: PlatformId,
}

impl Desk {
    fn new() -> Self {
        let documents = Documents {
            store: Arc::new(MemoryStore::new()),
            by: "a".into(),
            edited: Some(sync_channel(1).0),
        };
        let desk = PlatformId::parse("trading").unwrap();
        Self { documents, desk }
    }

    fn layouts(&self, user: &str) -> Layouts<'_> {
        Layouts {
            documents: &self.documents,
            desk: &self.desk,
            user: UserKey::of("https://login.example", user),
        }
    }

    /// Writes the team's workspace `name`, as a sync does.
    fn publish(&self, name: &str, value: Value) {
        let place = Place {
            desk: self.desk.clone(),
            owner: Owner::Team,
            kind: Kind::Synced(SyncedKind::Workspace),
        };
        let mut document = document(1);
        document.value = value;
        let store = &self.documents.store;
        let written = store.write(&place, &key(name), &document, &Expected::Absent);
        written.unwrap();
    }
}

fn key(name: &str) -> Key {
    Key::parse(name).unwrap()
}

fn json_with(app: &str) -> Value {
    json!({ "schemaVersion": 1, "channels": [], "windows": [{
        "appId": app, "instanceId": "1",
        "monitor": { "x": 0, "y": 0, "width": 1920, "height": 1080, "dpi": 96 },
        "bounds": { "x": 0, "y": 0, "width": 800, "height": 600 },
    }] })
}

/// A desk with one window, of `app`.
fn with(app: &str) -> WorkspaceSnapshot {
    serde_json::from_value(json_with(app)).unwrap()
}

#[test]
fn a_user_has_their_own_workspaces_and_the_teams() {
    let desk = Desk::new();
    let (alice, bob) = (desk.layouts("alice"), desk.layouts("bob"));
    desk.publish("Close", json_with("team"));
    desk.publish("Open", json_with("team"));
    alice.save(&key("Open"), with("chart"), NOW).unwrap();
    alice.save(&key("FX"), with("rates"), NOW).unwrap();
    alice.set_default(Some(&key("FX")), NOW).unwrap();
    let list = |layouts: &Layouts<'_>| {
        let infos = layouts.list().unwrap().into_iter();
        infos
            .map(|info| (info.name, info.team, info.default))
            .collect::<Vec<_>>()
    };
    let expected = [
        ("Close", true, false),
        ("FX", false, true),
        ("Open", false, false),
    ];
    assert_eq!(
        list(&alice),
        expected.map(|(name, team, default)| (name.to_owned(), team, default))
    );
    assert_eq!(list(&bob).len(), 2);
    assert_eq!(alice.get(&key("Open")).unwrap(), Some(with("chart")));
    alice.remove(&key("Open")).unwrap();
    assert_eq!(alice.get(&key("Open")).unwrap(), Some(with("team")));
    alice.set_default(None, NOW).unwrap();
    assert!(list(&alice).iter().all(|(.., default)| !default));
}

#[test]
fn a_desk_may_open_with_the_layouts_that_have_windows() {
    let desk = Desk::new();
    let alice = desk.layouts("alice");
    let morning = key("Morning");
    let choices = || -> Vec<_> {
        let choices = alice.choices(Some(&morning), |error| panic!("{error}"));
        choices.collect()
    };
    assert_eq!(choices(), []);
    desk.publish("Morning", json_with("team"));
    assert_eq!(choices(), [with("team")]);
    alice.save(&key("FX"), with("rates"), NOW).unwrap();
    alice.set_default(Some(&key("FX")), NOW).unwrap();
    assert_eq!(choices(), [with("rates"), with("team")]);
    alice.save_session(with("chart"), NOW).unwrap();
    assert_eq!(choices(), [with("chart"), with("rates"), with("team")]);
    let mut empty = with("chart");
    empty.windows.clear();
    alice.save_session(empty, NOW).unwrap();
    assert_eq!(choices(), [with("rates"), with("team")]);
    alice.remove(&key("FX")).unwrap();
    assert_eq!(choices(), [with("team")]);
}

#[test]
fn a_layout_that_cannot_be_read_is_passed_over() {
    let desk = Desk::new();
    let alice = desk.layouts("alice");
    let mut newer = with("chart");
    newer.schema_version = 2;
    alice.save_session(newer.clone(), NOW).unwrap();
    alice.save(&key("FX"), newer, NOW).unwrap();
    alice.set_default(Some(&key("FX")), NOW).unwrap();
    desk.publish("Morning", json_with("team"));
    let mut failed = Vec::new();
    let morning = key("Morning");
    let choices = alice.choices(Some(&morning), |error| failed.push(error));
    assert_eq!(choices.collect::<Vec<_>>(), [with("team")]);
    assert_eq!(failed, [StoreError::Newer, StoreError::Newer]);
    assert_eq!(alice.get(&key("FX")), Err(StoreError::Newer));
}
