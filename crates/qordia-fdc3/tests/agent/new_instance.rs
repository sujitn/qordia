//! Raises that say whether a new instance may, or must, handle the intent.

use proptest::prelude::*;
use qordia_core::InstanceId;
use qordia_fdc3::Launch;
use serde_json::{Value, json};

use crate::support::{Desk, Sent, apps, instrument, kinds, listen_for};

const DELIVERED: [(&str, &str); 2] = [("c1", "intentEvent"), ("b1", "raiseIntentResponse")];

/// A blotter and a chart that listens for `intents`.
fn desk(intents: &[&str]) -> (Desk, InstanceId, InstanceId) {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    for intent in intents {
        listen_for(&mut desk, &chart, intent);
    }
    (desk, blotter, chart)
}

/// Raises `intent` at `target` (none when null), saying `new_instance`.
fn raise(
    desk: &mut Desk,
    from: &InstanceId,
    intent: &str,
    target: &Value,
    new_instance: bool,
) -> (Vec<Sent>, Option<Launch>) {
    let said = Some(new_instance);
    desk.raise_saying(from, Some(intent), &instrument("AAPL"), target, said)
}

#[test]
fn a_new_instance_is_launched_even_when_one_listens() {
    let (mut desk, blotter, _) = desk(&["ViewAnalysis", "ViewChart"]);
    let chart = json!({ "appId": "chart" });
    for target in [Value::Null, chart] {
        let (sent, launch) = raise(&mut desk, &blotter, "ViewAnalysis", &target, true);
        assert_eq!(sent, []);
        assert_eq!(launch.unwrap().app.as_str(), "chart");
    }
    // Several apps could launch: the user chooses among them, not among running instances.
    let (sent, _) = raise(&mut desk, &blotter, "ViewChart", &Value::Null, true);
    assert_eq!(
        apps(&sent[0].1["payload"]["appIntent"]),
        ["heatmap", "chart"]
    );
    // No app declares this one, so a new instance of none would take it.
    let (_, chart) = desk.blotter_and_chart();
    listen_for(&mut desk, &chart, "Undeclared");
    let (sent, _) = raise(&mut desk, &blotter, "Undeclared", &Value::Null, true);
    assert_eq!(sent[0].1["payload"]["error"], "NoAppsFound");
}

#[test]
fn a_running_instance_is_used_even_when_another_app_could_launch() {
    let (mut desk, blotter, _) = desk(&["ViewChart"]);
    for target in [Value::Null, json!({ "appId": "chart" })] {
        let (sent, launch) = raise(&mut desk, &blotter, "ViewChart", &target, false);
        assert_eq!((kinds(&sent), launch), (DELIVERED.to_vec(), None));
    }
    let second = desk.connect("c2", "chart");
    listen_for(&mut desk, &second, "ViewChart");
    let (sent, _) = raise(&mut desk, &blotter, "ViewChart", &Value::Null, false);
    let options = &sent[0].1["payload"]["appIntent"];
    assert_eq!(apps(options), ["chart/c1", "chart/c2"]);
}

#[test]
fn a_running_instance_that_does_not_listen_yet_is_waited_for() {
    let (mut desk, blotter, chart) = desk(&[]);
    let (sent, launch) = raise(&mut desk, &blotter, "ViewAnalysis", &Value::Null, false);
    assert_eq!((sent, launch), (vec![], None));
    let listened = listen_for(&mut desk, &chart, "ViewAnalysis");
    assert_eq!(kinds(&listened)[1..], DELIVERED);
}

#[test]
fn no_running_instance_is_an_error_of_its_own() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let chart = json!({ "appId": "chart" });
    for (intent, target, error) in [
        ("ViewAnalysis", &Value::Null, "TargetInstanceUnavailable"),
        ("ViewAnalysis", &chart, "TargetInstanceUnavailable"),
        ("ViewOrders", &chart, "NoAppsFound"),
        ("Undeclared", &Value::Null, "NoAppsFound"),
    ] {
        let (sent, launch) = raise(&mut desk, &blotter, intent, target, false);
        assert_eq!(sent[0].1["payload"]["error"], error, "{intent} {target}");
        assert_eq!(launch, None);
    }
}

#[test]
fn an_instance_named_as_the_target_is_used_whatever_is_said() {
    let (mut desk, blotter, _) = desk(&["ViewAnalysis"]);
    let target = json!({ "appId": "chart", "instanceId": "c1" });
    let (sent, launch) = raise(&mut desk, &blotter, "ViewAnalysis", &target, true);
    assert_eq!((kinds(&sent), launch), (DELIVERED.to_vec(), None));
}

#[test]
fn a_raise_for_a_context_goes_as_an_intent_the_running_instance_listens_for() {
    // The chart also declares `ViewChart`, which comes first.
    let (mut desk, blotter, _) = desk(&["ViewAnalysis"]);
    let target = json!({ "appId": "chart" });
    let (sent, launch) =
        desk.raise_saying(&blotter, None, &instrument("AAPL"), &target, Some(false));
    assert_eq!(sent[0].1["payload"]["intent"], "ViewAnalysis");
    assert_eq!(launch, None);
}

proptest! {
    #[test]
    fn what_the_app_said_is_never_disobeyed(
        listeners in proptest::collection::vec((any::<bool>(), 0..3_usize), 0..6),
        intent in 0..3_usize,
        at_chart in any::<bool>(),
        new_instance in any::<bool>(),
    ) {
        const INTENTS: [&str; 3] = ["ViewChart", "ViewAnalysis", "Undeclared"];
        let (mut desk, blotter, chart) = desk(&[]);
        for (at_blotter, intent) in listeners {
            let instance = if at_blotter { &blotter } else { &chart };
            listen_for(&mut desk, instance, INTENTS[intent]);
        }
        let target = if at_chart { json!({ "appId": "chart" }) } else { Value::Null };
        let (sent, launch) = raise(&mut desk, &blotter, INTENTS[intent], &target, new_instance);
        let used = kinds(&sent).iter().any(|(_, kind)| *kind == "intentEvent");
        prop_assert!(!(new_instance && used), "a running instance got it: {:?}", sent);
        prop_assert!(new_instance || launch.is_none(), "launched: {:?}", launch);
    }
}
