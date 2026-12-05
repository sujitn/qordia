//! State keys: who shares them, and which values leave this computer.
#![cfg(test)]

use std::sync::Arc;
use std::sync::mpsc::sync_channel;

use qordia_core::{AppId, AppKey, Limit, Timestamp};
use qordia_types::state_event_v1::StateScope;
use qordia_workspace::fakes::{MemoryStore, place};
use qordia_workspace::{
    Documents, Kind, Owner, Place, PlatformId, StateKey, StateStore, StoreError, SyncedKind,
    UserKey, sync,
};
use serde_json::{Value, json};

struct Desk(Documents);

impl Desk {
    fn new() -> Self {
        Self(Documents {
            store: Arc::new(MemoryStore::new()),
            by: "a".into(),
            edited: Some(sync_channel(1).0),
        })
    }

    fn set(&self, at: &StateKey, value: Value, sensitive: bool) -> Result<(), StoreError> {
        self.0.set_state(at, value, sensitive, Timestamp::EPOCH)
    }

    fn get(&self, at: &StateKey) -> Option<Value> {
        self.0.state(at).unwrap()
    }
}

fn platform() -> PlatformId {
    PlatformId::parse("trading").unwrap()
}

fn user(name: &str) -> UserKey {
    UserKey::of("https://login.example", name)
}

/// What `app` calls `theme` in `scope`, for `name`.
fn key(name: &str, app: &str, scope: StateScope) -> StateKey {
    named(name, app, scope, "theme")
}

/// What `app` calls `key` in `scope`, for `name`.
fn named(name: &str, app: &str, scope: StateScope, key: &str) -> StateKey {
    let app = AppKey::of(&AppId::parse(app).unwrap()).unwrap();
    StateKey::new(platform(), user(name), &app, scope, key).unwrap()
}

#[test]
fn each_scope_has_a_value_of_its_own() {
    let desk = Desk::new();
    let scopes = [StateScope::App, StateScope::User, StateScope::Machine];
    for scope in scopes {
        desk.set(&key("alice", "chart", scope), json!(scope), false)
            .unwrap();
    }
    for scope in scopes {
        let shared = scope != StateScope::App;
        let value = |shared: bool| shared.then(|| json!(scope));
        assert_eq!(desk.get(&key("alice", "chart", scope)), value(true));
        assert_eq!(desk.get(&key("alice", "news", scope)), value(shared));
        let everyone = scope == StateScope::Machine;
        assert_eq!(desk.get(&key("bob", "chart", scope)), value(everyone));
    }
    let mine = key("alice", "chart", StateScope::App);
    desk.0.remove_state(&mine).unwrap();
    desk.0.remove_state(&mine).unwrap();
    assert_eq!(desk.get(&mine), None);
}

#[test]
fn the_teams_state_is_read_only() {
    let desk = Desk::new();
    let team = key("alice", "chart", StateScope::Team);
    for sensitive in [false, true] {
        assert_eq!(
            desk.set(&team, json!(1), sensitive),
            Err(StoreError::ReadOnly)
        );
    }
    assert_eq!(desk.0.remove_state(&team), Err(StoreError::ReadOnly));
}

#[test]
fn a_sensitive_key_never_reaches_the_state_service() {
    let (desk, service) = (Desk::new(), MemoryStore::new());
    let at = key("alice", "chart", StateScope::User);
    desk.set(&at, json!("secret"), true).unwrap();
    desk.set(&at, json!("still secret"), false).unwrap();
    assert_eq!(desk.get(&at), Some(json!("still secret")));
    let owners = [Owner::User(user("alice")), Owner::Team, Owner::Machine];
    let kinds = SyncedKind::ALL.map(Kind::Synced);
    let kinds = kinds.into_iter().chain([Kind::Sensitive, Kind::Session]);
    for (owner, kind) in owners
        .iter()
        .flat_map(|o| kinds.clone().map(move |k| (o, k)))
    {
        let place = Place {
            desk: platform(),
            owner: owner.clone(),
            kind,
        };
        let report = sync(&place, &*desk.0.store, &service, "one");
        assert!(report.stopped.is_none() && report.refused.is_empty());
        assert_eq!(service.list(&place, None).unwrap().entries, []);
    }
}

#[test]
fn a_key_that_syncs_does_not_become_sensitive() {
    let desk = Desk::new();
    let at = key("alice", "chart", StateScope::App);
    desk.set(&at, json!(1), false).unwrap();
    assert_eq!(desk.set(&at, json!(2), true), Err(StoreError::NotSensitive));
    desk.0.remove_state(&at).unwrap();
    desk.set(&at, json!(2), true).unwrap();
    assert_eq!(desk.get(&at), Some(json!(2)));
}

#[test]
fn a_deleted_key_has_no_value_from_another_computer_either() {
    let (here, there, service) = (Desk::new(), Desk::new(), MemoryStore::new());
    let at = key("alice", "chart", StateScope::App);
    here.set(&at, json!("secret"), true).unwrap();
    there.set(&at, json!("open"), false).unwrap();
    for desk in [&there, &here] {
        sync(
            &place(&platform(), SyncedKind::State),
            &*desk.0.store,
            &service,
            "one",
        );
    }
    assert_eq!(here.get(&at), Some(json!("secret")));
    here.0.remove_state(&at).unwrap();
    assert_eq!(here.get(&at), None);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "some 400 saves, slow under Miri; the test step runs it"
)]
fn one_app_leaves_room_for_the_others() {
    let (desk, service) = (Desk::new(), MemoryStore::new());
    let key = |app, n: usize| named("alice", app, StateScope::App, &n.to_string());
    let set = |app, n| desk.set(&key(app, n), json!(n), false);
    let max = Limit::KeysPerApp.max();
    for n in 0..max {
        set("chart", n).unwrap();
    }
    let full = set("chart", max);
    assert!(matches!(full, Err(StoreError::Limit(_))), "{full:?}");
    set("chart", 0).unwrap();
    sync(
        &place(&platform(), SyncedKind::State),
        &*desk.0.store,
        &service,
        "one",
    );
    // Offline, many keys come and go. Only those the service knows about wait for it.
    for n in 0..4 * max {
        if n >= max {
            set("chart", n).unwrap();
        }
        desk.0.remove_state(&key("chart", n)).unwrap();
    }
    for n in 0..max {
        set("chart", 4 * max + n).unwrap();
    }
    set("news", 0).unwrap();
}

#[test]
fn a_value_has_a_largest_size() {
    let desk = Desk::new();
    let at = key("alice", "chart", StateScope::App);
    // And two quotes.
    let text = "a".repeat(Limit::StateBytes.max() - 2);
    desk.set(&at, json!(text), false).unwrap();
    let large = desk.set(&at, json!(format!("{text}a")), false);
    assert!(matches!(large, Err(StoreError::Limit(_))), "{large:?}");
}

#[test]
fn only_edits_that_leave_the_computer_ask_for_a_sync() {
    let (edited, edits) = sync_channel(1);
    let mut desk = Desk::new();
    desk.0.edited = Some(edited);
    let asks = |scope, sensitive| {
        desk.set(&key("alice", "chart", scope), json!(1), sensitive)
            .unwrap();
        edits.try_recv().is_ok()
    };
    assert!(asks(StateScope::App, false));
    assert!(!asks(StateScope::Machine, false));
    assert!(!asks(StateScope::User, true));
}
