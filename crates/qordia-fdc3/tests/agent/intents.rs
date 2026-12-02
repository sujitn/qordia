//! Intent listeners, `findIntent` and `findIntentsByContext`.

use proptest::prelude::*;
use qordia_core::{InstanceId, Limit};
use serde_json::{Value, json};

use crate::support::{Desk, INSTRUMENT, instrument};

const PORTFOLIO: &str = "fdc3.portfolio";

/// The apps an `AppIntent` lists: each app id, with `/` and the instance id for an instance.
fn apps(app_intent: &Value) -> Vec<String> {
    let app = |app: &Value| {
        let id = app["appId"].as_str().unwrap();
        match app["instanceId"].as_str() {
            Some(instance) => format!("{id}/{instance}"),
            None => id.to_owned(),
        }
    };
    app_intent["apps"]
        .as_array()
        .unwrap()
        .iter()
        .map(app)
        .collect()
}

/// The apps `findIntent` lists for `payload`.
fn find(desk: &mut Desk, from: &InstanceId, payload: &Value) -> Vec<String> {
    apps(&desk.answer(from, "findIntentRequest", payload)["appIntent"])
}

fn add_intent_listener(desk: &mut Desk, instance: &InstanceId, intent: &str) -> Value {
    desk.answer(
        instance,
        "addIntentListenerRequest",
        &json!({ "intent": intent }),
    )
}

#[test]
fn find_intent_lists_the_manifest_apps_in_its_order() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let found = desk.answer(
        &blotter,
        "findIntentRequest",
        &json!({ "intent": "ViewChart" }),
    );
    assert_eq!(apps(&found["appIntent"]), ["heatmap", "chart"]);
    let intent = json!({ "name": "ViewChart", "displayName": "Chart it" });
    assert_eq!(found["appIntent"]["intent"], intent);
    for (context, expected) in [
        (instrument("AAPL"), &["heatmap", "chart"][..]),
        (json!({ "type": PORTFOLIO }), &["heatmap"]),
    ] {
        let payload = json!({ "intent": "ViewChart", "context": context });
        assert_eq!(find(&mut desk, &blotter, &payload), expected);
    }
}

#[test]
fn find_intent_matches_result_types() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    for (intent, result_type, found) in [
        ("ViewAnalysis", "channel", Some("chart")),
        ("ViewAnalysis", "channel<fdc3.timeseries>", Some("chart")),
        ("ViewAnalysis", "fdc3.timeseries", None),
        ("ViewOrders", "fdc3.order", Some("blotter")),
        ("ViewOrders", "channel", None),
        ("ViewChart", "fdc3.order", None),
    ] {
        let payload = json!({ "intent": intent, "resultType": result_type });
        if let Some(app) = found {
            assert_eq!(find(&mut desk, &blotter, &payload), [app], "{payload}");
        } else {
            let error = desk.error(&blotter, "findIntentRequest", &payload);
            assert_eq!(error, "NoAppsFound", "{payload}");
        }
    }
}

#[test]
fn find_intent_refuses_unknown_intents_and_bad_contexts() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    for (payload, error) in [
        (json!({ "intent": "Nope" }), "NoAppsFound"),
        (
            json!({ "intent": "ViewChart", "context": { "type": "fdc3.contact" } }),
            "NoAppsFound",
        ),
        (
            json!({ "intent": "ViewChart", "context": { "id": 1 } }),
            "MalformedContext",
        ),
    ] {
        assert_eq!(desk.error(&blotter, "findIntentRequest", &payload), error);
    }
}

#[test]
fn find_intent_lists_the_instances_that_take_it_now() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    let view_chart = json!({ "intent": "ViewChart" });
    assert_eq!(find(&mut desk, &blotter, &view_chart), ["heatmap", "chart"]);
    add_intent_listener(&mut desk, &chart, "ViewChart");
    // The blotter's app does not declare the intent, so its listener takes any context...
    add_intent_listener(&mut desk, &blotter, "ViewChart");
    let all = ["heatmap", "chart", "blotter/b1", "chart/c1"];
    assert_eq!(find(&mut desk, &blotter, &view_chart), all);
    let portfolio = json!({ "intent": "ViewChart", "context": { "type": PORTFOLIO } });
    assert_eq!(
        find(&mut desk, &blotter, &portfolio),
        ["heatmap", "blotter/b1"]
    );
    // ...but gives no result anyone can count on.
    let orders = json!({ "intent": "ViewChart", "resultType": "fdc3.order" });
    assert_eq!(
        desk.error(&blotter, "findIntentRequest", &orders),
        "NoAppsFound"
    );

    let added = add_intent_listener(&mut desk, &chart, "ViewAnalysis");
    let analysis = json!({ "intent": "ViewAnalysis" });
    assert_eq!(find(&mut desk, &blotter, &analysis), ["chart", "chart/c1"]);
    let unsubscribe = json!({ "listenerUUID": added["listenerUUID"] });
    desk.ask(&chart, "intentListenerUnsubscribeRequest", &unsubscribe);
    assert_eq!(find(&mut desk, &blotter, &analysis), ["chart"]);
    desk.close(&blotter);
    assert_eq!(
        find(&mut desk, &chart, &view_chart),
        ["heatmap", "chart", "chart/c1"]
    );
}

#[test]
fn intent_names_are_checked() {
    let mut desk = Desk::new();
    let chart = desk.connect("c1", "chart");
    let long = "I".repeat(Limit::IdLength.max());
    assert!(add_intent_listener(&mut desk, &chart, &long)["listenerUUID"].is_string());
    for name in [String::new(), format!("{long}I")] {
        let refused = desk.error(
            &chart,
            "addIntentListenerRequest",
            &json!({ "intent": name }),
        );
        assert_eq!(refused, "InvalidArguments");
    }
}

#[test]
fn find_intents_by_context_lists_each_intent_in_manifest_order() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let mut by_context = |context: Value| {
        let payload = json!({ "context": context });
        desk.answer(&blotter, "findIntentsByContextRequest", &payload)
    };
    let found = by_context(instrument("AAPL"));
    let found = found["appIntents"].as_array().unwrap();
    let names: Vec<_> = found.iter().map(|i| i["intent"]["name"].clone()).collect();
    assert_eq!(names, ["ViewOrders", "ViewChart", "ViewAnalysis"]);
    assert_eq!(apps(&found[1]), ["heatmap", "chart"]);
    let found = by_context(json!({ "type": PORTFOLIO }));
    assert_eq!(found["appIntents"].as_array().unwrap().len(), 1);
    assert_eq!(apps(&found["appIntents"][0]), ["heatmap"]);
    let none = json!({ "error": "NoAppsFound" });
    assert_eq!(by_context(json!({ "type": "fdc3.contact" })), none);
}

/// An intent an app declares, with the context types it takes.
type Declared = (&'static str, &'static [&'static str]);

/// The desk's apps in manifest order, each with the intents it declares and the context types
/// each takes.
const DECLARED: [(&str, &[Declared]); 3] = [
    ("blotter", &[("ViewOrders", &[INSTRUMENT])]),
    ("heatmap", &[("ViewChart", &[INSTRUMENT, PORTFOLIO])]),
    (
        "chart",
        &[
            ("ViewChart", &[INSTRUMENT]),
            ("ViewAnalysis", &[INSTRUMENT]),
        ],
    ),
];
const INTENTS: [&str; 3] = ["ViewChart", "ViewAnalysis", "ViewOrders"];
const CONTEXT_TYPES: [&str; 3] = [INSTRUMENT, PORTFOLIO, "fdc3.contact"];

/// Whether `app` declares `intent` at all, and whether it declares it for `context_type`.
fn declares(app: &str, intent: &str, context_type: Option<&str>) -> (bool, bool) {
    let declared = DECLARED.iter().find(|(id, _)| *id == app).unwrap().1;
    let found = declared.iter().find(|(name, _)| *name == intent);
    let takes = |(_, contexts): &Declared| context_type.is_none_or(|t| contexts.contains(&t));
    (found.is_some(), found.is_some_and(takes))
}

proptest! {
    /// `findIntent` lists exactly the manifest apps that declare the intent for the context,
    /// in manifest order, then exactly the instances that listen for it and whose app declares
    /// it for the context or does not declare it at all.
    #[test]
    fn find_intent_lists_exactly_the_apps_that_handle_it(
        listeners in proptest::collection::vec((0..3_usize, 0..3_usize), 0..8),
        intent in 0..3_usize,
        context_type in proptest::option::of(0..3_usize),
    ) {
        let mut desk = Desk::new();
        let connect = |(at, (app, _)): (usize, &(&str, _))| desk.connect(&format!("i{at}"), app);
        let instances: Vec<_> = DECLARED.iter().enumerate().map(connect).collect();
        for (at, listened) in &listeners {
            add_intent_listener(&mut desk, &instances[*at], INTENTS[*listened]);
        }
        let (intent, context_type) = (INTENTS[intent], context_type.map(|t| CONTEXT_TYPES[t]));
        let mut payload = json!({ "intent": intent });
        if let Some(context_type) = context_type {
            payload["context"] = json!({ "type": context_type });
        }
        let declaring = DECLARED.iter().filter(|(app, _)| declares(app, intent, context_type).1);
        let mut expected: Vec<String> = declaring.map(|(app, _)| (*app).to_owned()).collect();
        // Instances come in id order, which here is manifest order too.
        for (at, (app, _)) in DECLARED.iter().enumerate() {
            let listens = listeners.iter().any(|(i, l)| *i == at && INTENTS[*l] == intent);
            let (any, matching) = declares(app, intent, context_type);
            if listens && (matching || !any) {
                expected.push(format!("{app}/i{at}"));
            }
        }
        if expected.is_empty() {
            prop_assert_eq!(desk.error(&instances[0], "findIntentRequest", &payload), "NoAppsFound");
        } else {
            prop_assert_eq!(find(&mut desk, &instances[0], &payload), expected);
        }
    }
}
