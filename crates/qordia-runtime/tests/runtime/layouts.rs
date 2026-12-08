//! Saving the desk and opening it as it was.

use core::time::Duration;
use std::sync::Arc;

use qordia_core::{InstanceId, Limit};
use qordia_permissions::Command;
use qordia_runtime::RuntimeError;
use qordia_types::ErrorCode;
use qordia_windows::fakes::{Request, monitor};
use qordia_windows::{Area, Corner, HostEvent, Spot, WindowSpec};
use serde_json::{Value, json};

use crate::support::{Answered, Desk, app, desk, desk_for, sign_in, sign_in_page, signed_in};

const SAVED: Duration = Duration::from_millis(500);
pub(crate) const CHANNEL: &str = "fdc3.channel.1";

fn opened(requests: &[Request]) -> Vec<&WindowSpec> {
    let specs = requests.iter().filter_map(|request| match request {
        Request::Open(spec) => Some(spec),
        _ => None,
    });
    specs.collect()
}

/// The apps in `requests` that open, in order.
pub(crate) fn apps(requests: &[Request]) -> Vec<&str> {
    let mut apps: Vec<&str> = opened(requests)
        .iter()
        .map(|spec| spec.app.as_str())
        .collect();
    apps.sort_unstable();
    apps
}

/// An instance of `app` whose window is open.
pub(crate) fn open(desk: &Desk, app_id: &str) -> InstanceId {
    let instance = desk.open(app_id);
    desk.host.take();
    instance
}

/// An instance of `app` whose page has joined the agent.
fn joined(desk: &Desk, app_id: &str) -> InstanceId {
    let instance = open(desk, app_id);
    desk.runtime.fdc3_connect(&instance, || {}).unwrap();
    instance
}

pub(crate) fn move_to(desk: &Desk, instance: &InstanceId, x: i32, y: i32) {
    let moved = HostEvent::Moved {
        instance: instance.clone(),
        corner: Corner { x, y, dpi: 96 },
    };
    desk.runtime.on_host_event(&moved).unwrap();
}

pub(crate) fn instrument(ticker: &str) -> Value {
    json!({ "type": "fdc3.instrument", "id": { "ticker": ticker } })
}

pub(crate) fn broadcast(desk: &Desk, from: &InstanceId, context: &Value) {
    let payload = json!({ "channelId": CHANNEL, "context": context });
    desk.post(from, "broadcastRequest", &payload);
}

/// What the agent answers `kind` from `from` with.
fn ask(desk: &Desk, from: &InstanceId, kind: &str, payload: &Value) -> Value {
    desk.sent.take();
    desk.post(from, kind, payload);
    desk.one_sent().1["payload"].clone()
}

pub(crate) fn current(desk: &Desk, from: &InstanceId) -> Value {
    let payload = json!({ "channelId": CHANNEL, "contextType": null });
    ask(desk, from, "getCurrentContextRequest", &payload)
}

/// A desk that has just opened, with a dock, which may manage workspaces.
fn with_dock() -> (Desk, InstanceId) {
    let desk = desk();
    desk.runtime.start();
    desk.serve();
    let dock = open(&desk, "dock");
    (desk, dock)
}

pub(crate) fn save(desk: &Desk, from: &InstanceId, name: &str) -> Answered {
    desk.call(from, Command::SaveWorkspace, &json!({ "name": name }))
}

#[test]
fn a_desk_comes_back_as_it_was() {
    let desk = desk();
    desk.runtime.start();
    desk.serve();
    let ladder = joined(&desk, "ladder");
    move_to(&desk, &ladder, 300, 200);
    let join = json!({ "channelId": CHANNEL });
    desk.post(&ladder, "joinUserChannelRequest", &join);
    broadcast(&desk, &ladder, &instrument("IBM"));
    desk.runtime.quit();
    let kept = json!({ "state": { "zoom": 2 } });
    desk.call(&ladder, Command::SaveAppState, &kept).ok();
    desk.wait(Duration::from_millis(499));
    assert!(!desk.host.take().contains(&Request::Quit));
    desk.wait(Duration::from_millis(1));
    assert!(desk.host.take().contains(&Request::Quit));

    // It is saved again before its page has loaded, and comes back all the same.
    let loading = desk.again();
    loading.serve();
    loading.runtime.quit();
    loading.wait(SAVED);

    let next = loading.again();
    let requests = next.serve();
    assert_eq!(apps(&requests), ["blotter", "chart", "ladder"]);
    let spec = opened(&requests).into_iter();
    let spec = spec.max_by_key(|spec| spec.app.clone()).unwrap();
    let corner = Corner {
        x: 300,
        y: 200,
        dpi: 96,
    };
    assert_eq!(
        (spec.app.as_str(), spec.spot),
        ("ladder", Some(Spot::Corner(corner)))
    );
    let ladder = &spec.instance;
    let state = next.call(ladder, Command::GetSavedState, &json!({})).ok();
    assert_eq!(state, json!({ "zoom": 2 }));
    next.runtime.fdc3_connect(ladder, || {}).unwrap();
    let on = ask(&next, ladder, "getCurrentChannelRequest", &json!({}));
    assert_eq!(on["channel"]["id"], CHANNEL);
    let latest = current(&next, ladder);
    assert_eq!(latest["context"], instrument("IBM"));
    let source = json!({ "appId": "ladder", "instanceId": ladder.to_string() });
    assert_eq!(latest["metadata"]["source"], source);
}

#[test]
fn workspaces_are_saved_restored_and_deleted() {
    let (desk, dock) = with_dock();
    let saved = save(&desk, &dock, "Morning");
    assert!(saved.is_waiting());
    desk.wait(SAVED);
    assert_eq!(saved.ok(), Value::Null);
    let call = |from: &InstanceId, command, args: &Value| desk.call(from, command, args);
    let morning = json!({ "name": "Morning" });
    call(&dock, Command::SetDefaultWorkspace, &morning).ok();
    let listed = call(&dock, Command::ListWorkspaces, &json!({})).ok();
    let expected = json!([{ "name": "Morning", "team": false, "default": true }]);
    assert_eq!(listed, expected);

    let ladder = open(&desk, "ladder");
    desk.host.take();
    call(&dock, Command::RestoreWorkspace, &morning).ok();
    let requests = desk.serve();
    assert!(requests.contains(&Request::Close(ladder)));
    // The windows of the workspace open once the others have closed.
    let last = requests
        .iter()
        .rposition(|r| matches!(r, Request::Close(_)));
    let first = requests.iter().position(|r| matches!(r, Request::Open(_)));
    assert!(last < first, "{requests:?}");
    assert_eq!(apps(&requests), ["blotter", "chart", "dock"]);

    let dock = opened(&requests)
        .into_iter()
        .find(|s| s.app.as_str() == "dock");
    let dock = dock.unwrap().instance.clone();
    call(&dock, Command::DeleteWorkspace, &morning).ok();
    for command in [Command::RestoreWorkspace, Command::SetDefaultWorkspace] {
        let gone = call(&dock, command, &morning).error();
        assert_eq!(gone.0, ErrorCode::NotFound);
    }
    let chart = open(&desk, "chart");
    let denied = save(&desk, &chart, "Mine").error();
    assert_eq!(denied.0, ErrorCode::PermissionDenied);
}

#[test]
fn a_workspace_reopens_on_the_monitors_seen_last_when_the_host_cannot_tell() {
    let (desk, dock) = with_dock();
    desk.runtime.tick();
    let saved = save(&desk, &dock, "Morning");
    desk.wait(SAVED);
    assert_eq!(saved.ok(), Value::Null);
    desk.host.plug(vec![]);
    desk.host.take();
    let morning = json!({ "name": "Morning" });
    desk.call(&dock, Command::RestoreWorkspace, &morning).ok();
    let requests = desk.serve();
    let placed: Vec<_> = opened(&requests)
        .iter()
        .map(|spec| (spec.app.as_str(), spec.spot.is_some()))
        .collect();
    assert_eq!(placed, [("blotter", true), ("chart", true), ("dock", true)]);
}

#[test]
fn only_so_many_saves_wait_at_once() {
    let (desk, dock) = with_dock();
    let mut saves: Vec<Answered> = Vec::new();
    saves.extend((0..=Limit::PendingSaves.max()).map(|_| save(&desk, &dock, "Morning")));
    assert_eq!(saves.pop().unwrap().error().0, ErrorCode::LimitExceeded);
    desk.wait(SAVED);
    for saved in saves {
        saved.ok();
    }
}

#[test]
fn the_desk_is_saved_while_it_runs() {
    let (desk, _) = with_dock();
    desk.events.take();
    desk.wait(Duration::from_secs(29));
    assert_eq!(desk.event_types(), [""; 0]);
    desk.wait(Duration::from_secs(1));
    assert_eq!(desk.event_types(), ["workspace.saving"]);
    desk.wait(SAVED);
    // Nobody quits it: the power fails.
    assert_eq!(apps(&desk.again().serve()), ["blotter", "chart", "dock"]);
}

#[test]
fn a_desk_is_not_saved_while_its_windows_come_and_go() {
    let (desk, dock) = with_dock();
    let late = desk.runtime.launch_app(&app("ladder")).unwrap();
    let saved = save(&desk, &dock, "Morning");
    desk.wait(SAVED);
    assert!(saved.is_waiting());
    desk.opened(&late);
    desk.runtime.tick();
    saved.ok();

    let name = json!({ "name": "Morning" });
    let lost = save(&desk, &dock, "Evening");
    desk.call(&dock, Command::RestoreWorkspace, &name).ok();
    assert_eq!(lost.error().0, ErrorCode::Conflict);

    let (desk, dock) = with_dock();
    desk.runtime.launch_app(&app("ladder")).unwrap();
    let saved = save(&desk, &dock, "Morning");
    desk.wait(Duration::from_secs(5));
    assert_eq!(saved.error().0, ErrorCode::Conflict);
}

#[test]
fn each_user_gets_their_own_desk() {
    let desk = signed_in();
    let chart = joined(&desk, "chart");
    broadcast(&desk, &chart, &instrument("IBM"));
    let sign_out = || {
        sign_in_page(&desk, Command::SignOut);
        desk.wait(Duration::from_secs(1));
        desk.serve()
    };
    sign_out();
    desk.user.set("bob");
    sign_in(&desk);
    let requests = desk.serve();
    assert_eq!(apps(&requests), ["blotter", "chart"]);
    let chart = joined(&desk, "chart");
    assert_eq!(current(&desk, &chart)["context"], Value::Null);
    sign_out();
    desk.user.set("alice");
    sign_in(&desk);
    assert_eq!(apps(&desk.serve()), ["blotter", "chart", "chart"]);
    let chart = joined(&desk, "chart");
    assert_eq!(current(&desk, &chart)["context"], instrument("IBM"));
}

#[test]
fn apps_the_desk_no_longer_has_stay_away() {
    let (desk, dock) = with_dock();
    save(&desk, &dock, "Morning");
    desk.runtime.quit();
    desk.wait(SAVED);
    let text = include_str!("../fixtures/qordia.json").replace("\"dock\"", "\"toolbar\"");
    let location = desk.runtime.manifest().location();
    let manifest = qordia_manifest::parse(text.as_bytes(), location).unwrap();
    let next = desk_for(manifest, Arc::clone(&desk.store));
    next.runtime.start();
    assert_eq!(apps(&next.serve()), ["blotter", "chart"]);
    // Without any of its windows, the session makes room for the start workspace.
    let renamed = text
        .replace("\"blotter\"", "\"trades\"")
        .replace("\"chart\"", "\"prices\"");
    let manifest = qordia_manifest::parse(renamed.as_bytes(), location).unwrap();
    let next = desk_for(manifest, Arc::clone(&desk.store));
    next.runtime.start();
    assert_eq!(apps(&next.serve()), ["prices", "trades"]);
}

#[test]
fn windows_come_back_from_a_monitor_that_is_gone() {
    let desk = desk();
    let area = Area {
        x: 1920,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let side = qordia_windows::Monitor {
        name: None,
        area,
        work: area,
        dpi: 96,
    };
    desk.host.plug(vec![monitor(), side]);
    open(&desk, "blotter");
    let chart = open(&desk, "chart");
    move_to(&desk, &chart, 2500, 100);
    let settle = || {
        desk.runtime.tick();
        desk.runtime.tick();
        desk.serve()
    };
    settle();
    desk.host.plug(vec![monitor()]);
    desk.runtime.tick();
    assert_eq!(desk.serve(), [], "the window system may move it first");
    desk.runtime.tick();
    let requests = desk.serve();
    let [Request::Move(moved, Spot::Corner(corner))] = &requests[..] else {
        panic!("{requests:?}")
    };
    assert_eq!((moved, corner.x), (&chart, 1920 - 1024));
    assert_eq!(settle(), []);
}

#[test]
fn nothing_else_opens_while_a_layout_waits() {
    let (desk, dock) = with_dock();
    let ladder = joined(&desk, "ladder");
    let saved = save(&desk, &dock, "Morning");
    desk.wait(SAVED);
    saved.ok();
    let name = json!({ "name": "Morning" });
    desk.call(&dock, Command::RestoreWorkspace, &name).ok();
    let closing = desk.host.take();
    desk.post(
        &ladder,
        "openRequest",
        &json!({ "app": { "appId": "chart" } }),
    );
    let refused = desk.runtime.launch_app(&app("chart"));
    assert!(
        matches!(refused, Err(RuntimeError::Unsettled)),
        "{refused:?}"
    );
    assert_eq!(apps(&desk.host.take()), [""; 0]);
    for event in closing.iter().filter_map(Request::report) {
        desk.runtime.on_host_event(&event).unwrap();
    }
    assert_eq!(apps(&desk.serve()), ["blotter", "chart", "dock", "ladder"]);
}
