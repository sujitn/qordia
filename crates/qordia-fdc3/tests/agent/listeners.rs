//! Intent listeners that take some context types only.

use qordia_core::{InstanceId, Limit};
use serde_json::{Value, json};

use crate::support::{Desk, apps, instrument, kinds};

/// An intent no app declares, so its listeners alone say who takes it.
const INTENT: &str = "Undeclared";

fn listen(desk: &mut Desk, instance: &InstanceId, types: &[&str]) -> Value {
    let payload = json!({ "intent": INTENT, "contextTypes": types });
    desk.answer(instance, "addIntentListenerRequest", &payload)
}

#[test]
fn a_listener_takes_only_the_types_it_lists() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    listen(&mut desk, &chart, &["fdc3.instrument", "fdc3.portfolio"]);
    let contact = json!({ "type": "fdc3.contact" });
    let find = |context: &Value| json!({ "intent": INTENT, "context": context });
    let found = desk.answer(&blotter, "findIntentRequest", &find(&instrument("AAPL")));
    assert_eq!(apps(&found["appIntent"]), ["chart/c1"]);
    assert_eq!(
        desk.error(&blotter, "findIntentRequest", &find(&contact)),
        "NoAppsFound"
    );
    let (sent, _) = desk.raise(&blotter, Some(INTENT), &instrument("AAPL"), &Value::Null);
    assert_eq!(kinds(&sent)[0], ("c1", "intentEvent"));
    let (sent, _) = desk.raise(&blotter, Some(INTENT), &contact, &Value::Null);
    assert_eq!(sent[0].1["payload"]["error"], "NoAppsFound");
}

#[test]
fn an_intent_waits_for_a_listener_that_takes_its_context() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    let at_c1 = json!({ "appId": "chart", "instanceId": "c1" });
    desk.raise(&blotter, Some("ViewChart"), &instrument("AAPL"), &at_c1);
    let add = |types: &[&str]| json!({ "intent": "ViewChart", "contextTypes": types });
    let kind = "addIntentListenerRequest";
    let other = desk.post(&chart, kind, &add(&["fdc3.contact"]));
    assert_eq!(kinds(&other), [("c1", "addIntentListenerResponse")]);
    let taken = desk.post(&chart, kind, &add(&["fdc3.instrument"]));
    assert_eq!(kinds(&taken)[1], ("c1", "intentEvent"));
}

#[test]
fn listeners_of_an_instance_must_not_overlap() {
    let conflict = json!({ "error": "IntentListenerConflict" });
    for (held, added, conflicts) in [
        (&["a", "b"][..], &["c"][..], false),
        (&["a", "b"], &["c", "b"], true),
        (&["a"], &[], true),
        (&[], &["a"], true),
        // The wire leaves an empty list out, so it means every type.
        (&[], &[], true),
    ] {
        let mut desk = Desk::new();
        let (blotter, chart) = desk.blotter_and_chart();
        let first = listen(&mut desk, &chart, held);
        let second = listen(&mut desk, &chart, added);
        assert_eq!(second == conflict, conflicts, "{held:?} {added:?}");
        // Another instance is free to, and so is this one once the first has gone.
        assert!(listen(&mut desk, &blotter, added)["listenerUUID"].is_string());
        desk.ask(&chart, "intentListenerUnsubscribeRequest", &first);
        let again = listen(&mut desk, &chart, added);
        assert_eq!(again["listenerUUID"].is_string(), conflicts, "{added:?}");
    }
}

#[test]
fn a_listener_lists_at_most_the_cap_of_types() {
    let mut desk = Desk::new();
    let chart = desk.connect("c1", "chart");
    let max = Limit::ContextTypesPerListener.max();
    let types: Vec<String> = (0..=max).map(|n| format!("acme.t{n}")).collect();
    let types: Vec<&str> = types.iter().map(String::as_str).collect();
    let refused = json!({ "error": "InvalidArguments" });
    assert_eq!(listen(&mut desk, &chart, &types), refused);
    let taken = listen(&mut desk, &chart, &types[..max]);
    assert!(taken["listenerUUID"].is_string());
}
