//! Resolving raised intents, as a property: a raise at no app in particular goes where
//! `findIntent` says it can, and a raise at an app never reaches another.

use proptest::prelude::*;
use qordia_fdc3::Launch;
use serde_json::{Value, json};

use crate::support::{Desk, INSTRUMENT, Sent, apps, kinds};

/// The instances `i0` to `i3`, and their apps.
const INSTANCES: [&str; 4] = ["blotter", "heatmap", "chart", "chart"];
const APPS: [&str; 3] = ["blotter", "heatmap", "chart"];
const INTENTS: [&str; 3] = ["ViewChart", "ViewAnalysis", "ViewOrders"];
const CONTEXT_TYPES: [&str; 3] = [INSTRUMENT, "fdc3.portfolio", "fdc3.contact"];

/// The app of the instance `id`.
fn app_of(id: &str) -> &'static str {
    let at: usize = id.trim_start_matches('i').parse().unwrap();
    INSTANCES[at]
}

/// The raise answered as `findIntent` found: nowhere when it found nothing; the one app's one
/// instance, or a new one when none runs; otherwise the choice among what it found.
fn goes_where_found(
    found: &Value,
    sent: &[Sent],
    launch: Option<&Launch>,
) -> Result<(), TestCaseError> {
    let answer = &sent.last().map_or(&Value::Null, |(_, message)| message)["payload"];
    if found.get("error").is_some() {
        prop_assert_eq!(answer, &json!({ "error": "NoAppsFound" }));
        return Ok(());
    }
    let listed = apps(&found["appIntent"]);
    let app = |entry: &String| entry.split('/').next().unwrap_or_default().to_owned();
    let one_app = listed.iter().all(|entry| app(entry) == app(&listed[0]));
    let running: Vec<&str> = listed
        .iter()
        .filter_map(|entry| entry.split('/').nth(1))
        .collect();
    match (one_app, running.as_slice()) {
        (true, [instance]) => {
            prop_assert_eq!(
                kinds(sent),
                [(*instance, "intentEvent"), ("i0", "raiseIntentResponse")]
            );
        }
        (true, []) => {
            let only = app(&listed[0]);
            prop_assert_eq!(launch.map(|l| l.app.as_str()), Some(only.as_str()));
            prop_assert!(sent.is_empty());
        }
        _ => prop_assert_eq!(apps(&answer["appIntent"]), listed),
    }
    Ok(())
}

/// A raise at `target` reaches only the target, and never offers a choice.
fn stays_with(target: &Value, sent: &[Sent], launch: Option<&Launch>) -> Result<(), TestCaseError> {
    let app = target["appId"].as_str().unwrap();
    if let Some(launch) = launch {
        prop_assert_eq!(launch.app.as_str(), app);
    }
    for (to, message) in sent {
        prop_assert!(message["payload"].get("appIntent").is_none());
        if message["type"] == "intentEvent" {
            prop_assert_eq!(app_of(to), app);
            if let Some(instance) = target["instanceId"].as_str() {
                prop_assert_eq!(to.as_str(), instance);
            }
        }
    }
    Ok(())
}

proptest! {
    #[test]
    fn a_raise_goes_where_find_intent_says_and_stays_with_its_target(
        listeners in proptest::collection::vec((0..4_usize, 0..3_usize), 0..8),
        intent in 0..3_usize,
        context_type in 0..3_usize,
        target in proptest::option::of((0..3_usize, proptest::option::of(0..4_usize))),
    ) {
        let mut desk = Desk::new();
        let connect = |(at, app): (usize, &&str)| desk.connect(&format!("i{at}"), app);
        let instances: Vec<_> = INSTANCES.iter().enumerate().map(connect).collect();
        for (at, listened) in &listeners {
            let payload = json!({ "intent": INTENTS[*listened] });
            desk.answer(&instances[*at], "addIntentListenerRequest", &payload);
        }
        let context = json!({ "type": CONTEXT_TYPES[context_type] });
        let target = target.map_or(Value::Null, |(app, instance)| {
            let mut target = json!({ "appId": APPS[app] });
            if let Some(instance) = instance {
                target["instanceId"] = json!(format!("i{instance}"));
            }
            target
        });
        let find = json!({ "intent": INTENTS[intent], "context": context });
        let found = desk.answer(&instances[0], "findIntentRequest", &find);
        let (sent, launch) = desk.raise(&instances[0], Some(INTENTS[intent]), &context, &target);
        if target.is_null() {
            goes_where_found(&found, &sent, launch.as_ref())?;
        } else {
            stays_with(&target, &sent, launch.as_ref())?;
        }
    }
}
