//! Modules in the directory: described like apps, never launched, and offered for intents only
//! while they run.

use qordia_core::InstanceId;
use serde_json::{Value, json};

use crate::support::{Desk, apps, instrument, kinds, listen_for, module};

/// A desk whose module `acme.audit` handles `ViewChart` and `ViewOrders` for instruments, and
/// a blotter on it.
fn desk() -> (Desk, InstanceId) {
    let intents = json!({
        "ViewChart": { "contexts": ["fdc3.instrument"] },
        "ViewOrders": { "contexts": ["fdc3.instrument"], "displayName": "Audit orders" },
    });
    let mut desk = Desk::with_modules(&[module("acme.audit", &intents)]);
    let blotter = desk.connect("b1", "blotter");
    (desk, blotter)
}

fn find(desk: &mut Desk, from: &InstanceId) -> Vec<String> {
    let payload = json!({ "intent": "ViewChart" });
    apps(&desk.answer(from, "findIntentRequest", &payload)["appIntent"])
}

/// Raises `ViewChart` with an instrument at `target`, and returns what the agent sent.
fn raise_at(desk: &mut Desk, from: &InstanceId, target: &Value) -> Vec<(String, Value)> {
    let (sent, launch) = desk.raise(from, Some("ViewChart"), &instrument("AAPL"), target);
    assert_eq!(launch, None, "a module is never launched");
    sent
}

#[test]
fn a_module_is_described_but_never_opened() {
    let (mut desk, blotter) = desk();
    let payload = json!({ "app": { "appId": "acme.audit" } });
    let metadata = desk.answer(&blotter, "getAppMetadataRequest", &payload);
    assert_eq!(metadata["appMetadata"]["title"], "Audit log");
    assert_eq!(metadata["appMetadata"]["version"], "1.2.0");
    let (sent, launch) = desk.open(&blotter, &payload);
    assert_eq!(launch, None);
    assert_eq!(sent[0].1["payload"]["error"], "AppNotFound");
}

#[test]
fn a_module_handles_intents_only_while_it_runs() {
    let (mut desk, blotter) = desk();
    assert_eq!(find(&mut desk, &blotter), ["heatmap", "chart"]);
    let audit = desk.connect("m1", "acme.audit");
    listen_for(&mut desk, &audit, "ViewChart");
    assert_eq!(
        find(&mut desk, &blotter),
        ["heatmap", "chart", "acme.audit/m1"]
    );
    desk.close(&audit);
    assert_eq!(find(&mut desk, &blotter), ["heatmap", "chart"]);
}

#[test]
fn an_intent_raised_at_a_module_reaches_only_its_running_instance() {
    let (mut desk, blotter) = desk();
    let target = json!({ "appId": "acme.audit" });
    let refused = raise_at(&mut desk, &blotter, &target);
    assert_eq!(refused[0].1["payload"]["error"], "TargetAppUnavailable");
    let audit = desk.connect("m1", "acme.audit");
    assert_eq!(
        raise_at(&mut desk, &blotter, &target),
        [],
        "it waits to listen"
    );
    let listened = listen_for(&mut desk, &audit, "ViewChart");
    let expected = [
        ("m1", "addIntentListenerResponse"),
        ("m1", "intentEvent"),
        ("b1", "raiseIntentResponse"),
    ];
    assert_eq!(kinds(&listened), expected);
    let new = desk.raise_saying(
        &blotter,
        Some("ViewChart"),
        &instrument("AAPL"),
        &target,
        Some(true),
    );
    assert_eq!(new.1, None);
    assert_eq!(new.0[0].1["payload"]["error"], "TargetAppUnavailable");
}

#[test]
fn an_intent_is_named_only_by_handlers_on_offer() {
    let (mut desk, blotter) = desk();
    let payload = json!({ "intent": "ViewOrders" });
    let found = desk.answer(&blotter, "findIntentRequest", &payload);
    assert_eq!(found["appIntent"]["intent"]["displayName"], Value::Null);
    let audit = desk.connect("m1", "acme.audit");
    let found = desk.answer(&blotter, "findIntentRequest", &payload);
    assert_eq!(found["appIntent"]["intent"]["displayName"], Value::Null);
    listen_for(&mut desk, &audit, "ViewOrders");
    let found = desk.answer(&blotter, "findIntentRequest", &payload);
    assert_eq!(found["appIntent"]["intent"]["displayName"], "Audit orders");
}
