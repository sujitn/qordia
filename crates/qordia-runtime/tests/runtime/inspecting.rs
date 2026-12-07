//! A desk started with `--dev`: a module granted `desk.inspect` sees its windows, modules, FDC3
//! channels and listeners, and what happened lately.

use qordia_core::{InstanceId, Limit};
use qordia_permissions::Command;
use qordia_types::ErrorCode;
use qordia_windows::HostEvent;
use serde_json::{Value, json};

use crate::choosing::{desk_of, desk_with_modules, start, started, window};
use crate::commands::audit;
use crate::layouts::{broadcast, move_to};
use crate::support::{Answered, Desk, manifest_with_sign_in, sign_in, signed_in_on};

fn inspector() -> Value {
    json!({"id": "acme.inspector", "version": "1.0.0", "engine": "*", "title": "Inspector",
        "main": "index.js", "permissions": ["desk.inspect"]})
}

/// A desk started with `--dev`, with the inspector and the audit log.
fn dev_desk() -> (Desk, Vec<(String, InstanceId)>) {
    let mut desk = desk_of(&[inspector(), audit()]);
    desk.runtime = desk.runtime.with_dev(true);
    start(desk)
}

pub(crate) fn inspect(desk: &Desk, from: &InstanceId) -> Answered {
    desk.call_module(from, Command::InspectDesk, &json!({}))
}

/// The activity in `snapshot`, each entry as what happened, its detail and how many times.
pub(crate) fn activity(snapshot: &Value) -> Vec<(String, String, u64)> {
    let entries = snapshot["activity"].as_array().unwrap().iter();
    let entry = |e: &Value| {
        let text = |field: &str| e[field].as_str().unwrap().to_owned();
        (text("what"), text("detail"), e["count"].as_u64().unwrap())
    };
    entries.map(entry).collect()
}

pub(crate) fn once(what: &str, detail: &str) -> (String, String, u64) {
    (what.to_owned(), detail.to_owned(), 1)
}

#[test]
fn only_a_desk_started_with_dev_is_inspected_and_only_by_a_module_granted_it() {
    let (desk, opened) = started(&[inspector()]);
    let (code, message) = inspect(&desk, &window(&opened, "acme.inspector")).error();
    assert_eq!(code, ErrorCode::PermissionDenied);
    assert_eq!(
        message,
        "`desk.inspect` works only on a desk started with `--dev`"
    );

    let (desk, opened) = dev_desk();
    let (code, message) = inspect(&desk, &window(&opened, "acme.audit")).error();
    assert_eq!(code, ErrorCode::PermissionDenied);
    let needs = "module `acme.audit` needs the `desk.inspect` permission in its qordia-module.json";
    assert_eq!(message, needs);
    let blotter = window(&opened, "blotter");
    let (_, message) = desk
        .call(&blotter, Command::InspectDesk, &json!({}))
        .error();
    assert_eq!(message, "`inspect_desk` is for modules, not apps");
}

#[test]
fn the_snapshot_shows_the_desk_as_it_is() {
    let (desk, opened) = dev_desk();
    let (inspector, blotter) = (
        window(&opened, "acme.inspector"),
        window(&opened, "blotter"),
    );
    desk.runtime.fdc3_connect(&blotter, || {}).unwrap();
    broadcast(&desk, &blotter, &json!({ "type": "fdc3.instrument" }));
    desk.runtime.left_out(&[]);
    desk.runtime
        .left_out(&["module `acme.gone` cannot be read".to_owned()]);
    let snapshot = inspect(&desk, &inspector).ok();

    let windows = snapshot["windows"].as_array().unwrap().iter();
    let apps: Vec<&str> = windows.map(|w| w["appId"].as_str().unwrap()).collect();
    assert_eq!(apps, ["blotter", "chart"]);
    assert_eq!(
        snapshot["modules"][0],
        json!({ "id": "acme.inspector", "version": "1.0.0", "title": "Inspector",
            "permissions": ["desk.inspect"], "instanceId": inspector.as_str(), "shown": false })
    );
    assert_eq!(snapshot["modules"][1]["permissions"], json!([]));
    assert_eq!(
        snapshot["leftOut"],
        json!(["module `acme.gone` cannot be read"])
    );
    let latest = &snapshot["channels"][0]["contexts"][0];
    assert_eq!(latest["context"], json!({ "type": "fdc3.instrument" }));
    assert_eq!(snapshot["instances"][0]["instanceId"], blotter.as_str());
    let blotter_did = [
        once("connected", "blotter"),
        once("broadcastRequest", "fdc3.instrument fdc3.channel.1"),
    ];
    assert!(activity(&snapshot).ends_with(&blotter_did), "{snapshot}");
}

#[test]
fn the_activity_keeps_the_latest_and_counts_each_run_of_the_same() {
    let (desk, opened) = dev_desk();
    let (inspector, blotter) = (
        window(&opened, "acme.inspector"),
        window(&opened, "blotter"),
    );
    desk.runtime.fdc3_connect(&blotter, || {}).unwrap();
    for x in [10, 20, 30] {
        move_to(&desk, &blotter, x, 0);
    }
    let snapshot = inspect(&desk, &inspector).ok();
    let moves = activity(&snapshot).into_iter();
    let moves = moves.filter(|(what, ..)| what == "window.moved");
    let to_blotter = format!("to {blotter}");
    assert_eq!(
        moves.collect::<Vec<_>>(),
        [("window.moved".to_owned(), to_blotter, 3)]
    );

    let max = Limit::Activity.max();
    for i in 0..=max {
        broadcast(&desk, &blotter, &json!({ "type": format!("test.t{i}") }));
    }
    let entries = activity(&inspect(&desk, &inspector).ok());
    assert_eq!(entries.len(), max);
    let last = format!("test.t{max} fdc3.channel.1");
    assert_eq!(entries[max - 1], once("broadcastRequest", &last));
}

#[test]
fn the_activity_tells_what_the_agent_refused_and_not_what_never_connected() {
    let (desk, opened) = dev_desk();
    let (inspector, blotter, chart) = (
        window(&opened, "acme.inspector"),
        window(&opened, "blotter"),
        window(&opened, "chart"),
    );
    desk.runtime.fdc3_connect(&blotter, || {}).unwrap();
    let refused = json!({ "type": "broadcastRequest", "payload": { "context": "AAPL" } });
    let refused = desk.runtime.fdc3_post(&blotter, &refused.to_string());
    assert!(refused.is_err());
    desk.runtime
        .on_host_event(&HostEvent::Closed(chart))
        .unwrap();
    let entries = activity(&inspect(&desk, &inspector).ok());
    let did = |kind: &str| entries.iter().find(|(what, ..)| what == kind);
    let (_, detail, _) = did("broadcastRequest").unwrap();
    let why =
        "refused: malformed broadcastRequest (requestUuid unknown): missing field `channelId`";
    assert_eq!(detail, why);
    assert_eq!(did("disconnected"), None);
}

#[test]
fn nobody_inspects_a_signed_out_desk_and_a_new_session_starts_afresh() {
    let mut desk = desk_with_modules(manifest_with_sign_in(), &[inspector()]);
    desk.runtime = desk.runtime.with_dev(true);
    let opened = signed_in_on(&desk);
    let window = |id: &str| {
        let spec = opened.iter().find(|spec| spec.app.as_str() == id);
        spec.unwrap().instance.clone()
    };
    let (inspector, blotter) = (window("acme.inspector"), window("blotter"));
    desk.runtime.fdc3_connect(&blotter, || {}).unwrap();
    desk.runtime.sign_out();
    let (_, message) = inspect(&desk, &inspector).error();
    assert_eq!(message, "nobody is signed in to the desk");

    sign_in(&desk);
    let entries = activity(&inspect(&desk, &inspector).ok());
    assert!(
        !entries.contains(&once("connected", "blotter")),
        "{entries:?}"
    );
}
