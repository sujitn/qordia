//! Keeping the user's documents the same on this computer and in the state service.

use core::time::Duration;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;

use qordia_auth::{AccessToken, IdpError, Report};
use qordia_core::{InstanceId, lock};
use qordia_permissions::Command;
use qordia_runtime::{Caller, StateService};
use qordia_types::ErrorCode;
use qordia_types::state_v1::{Capabilities, StateDocument};
use qordia_workspace::fakes::{MemoryStore, document, documents};
use qordia_workspace::{
    Etag, Expected, Key, Kind, Owner, Page, Place, PlatformId, StateStore, StoreError, Stored,
    SyncedKind, UserKey,
};
use serde_json::{Value, json};

use crate::choosing::registry_of;
use crate::layouts::{apps, open, save};
use crate::modules::module_window;
use crate::settings::{changed, set as set_setting, toasts};
use crate::support::{Desk, ISSUER, desk_with, manifest_with_sign_in, respond, sign_in};

const THEME: &str = "shared/theme";

/// A state service in memory, which checks that a token only reaches the documents of its user.
#[derive(Clone, Default)]
struct Service(Arc<Inner>);

#[derive(Default)]
struct Inner {
    documents: MemoryStore,
    down: AtomicBool,
    /// Whether it refuses everyone the team's documents.
    private: AtomicBool,
    watching: Mutex<Option<SyncSender<()>>>,
    /// What the next sync waits for once it has its token.
    gate: Mutex<Option<Receiver<()>>>,
}

/// The service for the user with this token.
struct Store(Arc<Inner>, AccessToken);

impl StateService for Service {
    fn open(&self, token: AccessToken) -> Result<(Box<dyn StateStore>, Capabilities), StoreError> {
        let gate = lock(&self.0.gate).take();
        if let Some(gate) = gate {
            gate.recv().unwrap();
        }
        if self.0.down.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable("down".to_owned()));
        }
        let about = Capabilities {
            id: "fake".to_owned(),
            live: true,
        };
        Ok((Box::new(Store(self.0.clone(), token)), about))
    }

    fn watch(&self, _desk: &PlatformId, _token: &AccessToken, changed: SyncSender<()>) {
        *lock(&self.0.watching) = Some(changed);
    }

    fn stop(&self) {
        *lock(&self.0.watching) = None;
    }
}

impl Store {
    /// The documents, if the token's user may have those in `place`.
    fn at(&self, place: &Place) -> &MemoryStore {
        let (user, _) = self.1.expose().split_once('\'').unwrap();
        let own = Owner::User(UserKey::of(ISSUER, user));
        assert!([own, Owner::Team].contains(&place.owner), "{user} {place}");
        assert!(
            place.synced().is_some(),
            "{place} never leaves the computer"
        );
        &self.0.documents
    }
}

impl StateStore for Store {
    fn read(&self, place: &Place, key: &Key) -> Result<Option<Stored>, StoreError> {
        self.at(place).read(place, key)
    }

    fn write(
        &self,
        place: &Place,
        key: &Key,
        document: &StateDocument,
        expected: &Expected,
    ) -> Result<Etag, StoreError> {
        if let Some(changed) = &*lock(&self.0.watching) {
            let _waits_already = changed.try_send(());
        }
        self.at(place).write(place, key, document, expected)
    }

    fn remove(&self, place: &Place, key: &Key, expected: &Etag) -> Result<(), StoreError> {
        self.at(place).remove(place, key, expected)
    }

    fn list(&self, place: &Place, after: Option<&Key>) -> Result<Page, StoreError> {
        if place.owner == Owner::Team && self.0.private.load(Ordering::SeqCst) {
            return Err(StoreError::Denied("not yours".to_owned()));
        }
        self.at(place).list(place, after)
    }
}

impl Service {
    /// The values of the state that the service has of alice, by key.
    fn state(&self) -> Vec<(String, Value)> {
        let place = synced(Owner::User(UserKey::of(ISSUER, "alice")));
        let found = documents(&self.0.documents, &place).unwrap().into_iter();
        found
            .map(|(key, document)| (key.to_string(), document.value))
            .collect()
    }
}

/// The state of `owner` that syncs.
fn synced(owner: Owner) -> Place {
    Place {
        desk: PlatformId::parse("test-desk").unwrap(),
        owner,
        kind: Kind::Synced(SyncedKind::State),
    }
}

/// The desk on a computer that is new to alice, who has just signed in.
fn computer(service: &Service) -> Desk {
    computer_with(service, &[])
}

/// The desk on a computer that is new to alice, with a module for each manifest in `modules`.
fn computer_with(service: &Service, modules: &[Value]) -> Desk {
    let service = Arc::new(service.clone());
    let manifest = manifest_with_sign_in();
    let modules = registry_of(&manifest, modules);
    let desk = desk_with(manifest, modules, Arc::default(), Some(service));
    desk.runtime.start();
    sign_in(&desk);
    desk
}

/// Syncs `desk` once. Returns whether another sync is due.
fn sync(desk: &Desk) -> Result<bool, StoreError> {
    sync_while(desk, || respond(desk))
}

/// Syncs `desk` once, and does `answer` until that is done.
fn sync_while(desk: &Desk, answer: impl Fn()) -> Result<bool, StoreError> {
    let _edits = desk.due.try_recv();
    let runtime = &desk.runtime;
    thread::scope(|scope| {
        let syncing = scope.spawn(|| runtime.sync());
        while !syncing.is_finished() {
            answer();
        }
        syncing.join().unwrap()
    })?;
    Ok(desk.due.try_recv().is_ok())
}

/// A computer whose desk has opened, with a chart.
fn opened(service: &Service) -> (Desk, InstanceId) {
    let desk = computer(service);
    sync(&desk).unwrap();
    desk.serve();
    let chart = open(&desk, "chart");
    desk.events.take();
    (desk, chart)
}

fn set(desk: &Desk, chart: &InstanceId, value: &str, sensitive: bool) {
    let args = json!({
        "scope": "user", "key": "theme", "value": value, "sensitive": sensitive,
    });
    desk.call(chart, Command::SetState, &args).ok();
}

fn theme(desk: &Desk, chart: &InstanceId) -> Value {
    let args = json!({ "scope": "user", "key": "theme" });
    desk.call(chart, Command::GetState, &args).ok()
}

#[test]
fn a_layout_follows_the_user_to_a_new_computer() {
    let service = Service::default();
    let home = computer(&service);
    sync(&home).unwrap();
    assert_eq!(apps(&home.serve()), ["blotter", "chart"]);
    let dock = open(&home, "dock");
    let saved = save(&home, &dock, "Morning");
    home.wait(Duration::from_millis(500));
    saved.ok();
    let name = json!({ "name": "Morning" });
    home.call(&dock, Command::SetDefaultWorkspace, &name).ok();
    sync(&home).unwrap();

    let office = computer(&service);
    office.wait(Duration::from_millis(4999));
    assert_eq!(apps(&office.serve()), [""; 0], "it waits for the service");
    let chart = json!({ "appId": "chart" });
    let refused = office.call_as(&Caller::Launcher, Command::LaunchApp, &chart);
    assert_eq!(refused.error().0, ErrorCode::Conflict);
    sync(&office).unwrap();
    assert_eq!(apps(&office.serve()), ["blotter", "chart", "dock"]);
}

#[test]
fn a_new_computer_does_not_wait_long_for_the_service() {
    let service = Service::default();
    let slow = computer(&service);
    slow.wait(Duration::from_secs(5));
    assert_eq!(apps(&slow.serve()), ["blotter", "chart"]);

    service.0.down.store(true, Ordering::SeqCst);
    let offline = computer(&service);
    assert!(matches!(sync(&offline), Err(StoreError::Unavailable(_))));
    assert_eq!(apps(&offline.serve()), ["blotter", "chart"]);

    let no_token = computer(&service);
    let unreachable = || {
        for (id, _) in no_token.idp.take() {
            let error = IdpError::Unreachable("no network".to_owned());
            no_token
                .runtime
                .on_auth_report(Report::Answered(id, Err(error)));
        }
    };
    sync_while(&no_token, unreachable).unwrap_err();
    assert_eq!(apps(&no_token.serve()), ["blotter", "chart"]);
}

#[test]
fn a_place_the_service_refuses_does_not_stop_the_others() {
    let service = Service::default();
    let (desk, chart) = opened(&service);
    service.0.private.store(true, Ordering::SeqCst);
    set(&desk, &chart, "dark", false);
    assert!(matches!(sync(&desk), Err(StoreError::Denied(_))));
    assert_eq!(service.state(), [(THEME.to_owned(), json!("dark"))]);
}

#[test]
fn edits_made_offline_sync_later() {
    let service = Service::default();
    let (desk, chart) = opened(&service);
    service.0.down.store(true, Ordering::SeqCst);
    set(&desk, &chart, "dark", false);
    sync(&desk).unwrap_err();
    assert_eq!(service.state(), []);
    service.0.down.store(false, Ordering::SeqCst);
    assert!(sync(&desk).unwrap(), "the service tells of the change");
    assert!(!sync(&desk).unwrap(), "and then there is no other");
    assert_eq!(service.state(), [(THEME.to_owned(), json!("dark"))]);
}

#[test]
fn apps_hear_of_state_from_another_computer() {
    let service = Service::default();
    let ((home, there), (office, here)) = (opened(&service), opened(&service));
    set(&home, &there, "dark", false);
    sync(&home).unwrap();
    sync(&office).unwrap();
    let event = json!({
        "type": "state.changed", "scope": "user", "key": "theme", "value": "dark",
    });
    let events = office.events.take();
    let (heard, audience) = events.first().unwrap();
    assert_eq!((events.len(), heard), (1, &event));
    assert!(audience.contains(&here));
    assert_eq!(theme(&office, &here), "dark");

    let (limits, of_team) = (Key::shared("limits").unwrap(), synced(Owner::Team));
    let documents = &service.0.documents;
    documents
        .write(&of_team, &limits, &document(1), &Expected::Absent)
        .unwrap();
    sync(&office).unwrap();
    let events = office.events.take();
    let (event, audience) = events.first().unwrap();
    assert_eq!(
        (&event["scope"], &event["key"]),
        (&json!("team"), &json!("limits"))
    );
    assert!(audience.contains(&here));
}

#[test]
fn a_module_hears_of_its_setting_from_another_computer() {
    let service = Service::default();
    let (home, office) = (
        computer_with(&service, &[toasts()]),
        computer_with(&service, &[toasts()]),
    );
    let (there, here) = (
        module_window(&home).instance,
        module_window(&office).instance,
    );
    for desk in [&home, &office] {
        sync(desk).unwrap();
        desk.events.take();
    }
    set_setting(&home, &there, "seconds", &json!(8)).ok();
    sync(&home).unwrap();
    sync(&office).unwrap();
    assert_eq!(office.events.take(), [(changed(8), vec![here])]);
}

#[test]
fn sensitive_state_stays_when_another_computer_shares_its_key() {
    let service = Service::default();
    let ((home, there), (office, here)) = (opened(&service), opened(&service));
    set(&home, &there, "secret", true);
    sync(&home).unwrap();
    assert_eq!(service.state(), []);
    set(&office, &here, "dark", false);
    sync(&office).unwrap();
    sync(&home).unwrap();
    assert_eq!(theme(&home, &there), "secret");
    set(&home, &there, "new secret", false);
    sync(&home).unwrap();
    assert_eq!(service.state(), [(THEME.to_owned(), json!("dark"))]);
}

#[test]
fn a_sync_under_way_stays_with_its_user() {
    let service = Service::default();
    let (desk, chart) = opened(&service);
    set(&desk, &chart, "dark", false);
    let (go_on, gate) = sync_channel(1);
    *lock(&service.0.gate) = Some(gate);
    let runtime = &desk.runtime;
    thread::scope(|scope| {
        let syncing = scope.spawn(|| runtime.sync());
        while lock(&service.0.gate).is_some() {
            respond(&desk);
        }
        runtime.sign_out();
        desk.wait(Duration::from_secs(1));
        desk.wait(Duration::from_secs(1));
        desk.serve();
        desk.user.set("bob");
        sign_in(&desk);
        go_on.send(()).unwrap();
        syncing.join().unwrap().unwrap();
    });
    assert_eq!(service.state(), [(THEME.to_owned(), json!("dark"))]);
    assert_eq!(
        apps(&desk.serve()),
        [""; 0],
        "that was not bob's first sync"
    );
    sync(&desk).unwrap();
    assert_eq!(apps(&desk.serve()), ["blotter", "chart"]);
    runtime.sign_out();
    sync(&desk).unwrap();
    assert!(lock(&service.0.watching).is_none());
}
