//! What the resolver may show: only what the manifest and the window registry vouch for.

use qordia_core::Limit;
use qordia_runtime::IntentChoice;
use qordia_types::fdc3::AppIntent;
use serde_json::{Value, json};

use crate::support::{app, desk};

fn options(value: &Value) -> Vec<AppIntent> {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn choices_name_only_apps_that_handle_the_intent_and_their_own_instances() {
    let desk = desk();
    let chart = desk.runtime.launch_app(&app("chart")).unwrap();
    let blotter = desk.runtime.launch_app(&app("blotter")).unwrap();
    let offered = options(&json!([{
        "intent": { "name": "ViewChart", "displayName": "Send me your data" },
        "apps": [
            { "appId": "chart", "title": "Not the chart" },
            { "appId": "chart", "instanceId": chart.to_string() },
            { "appId": "chart" },
            { "appId": "chart", "instanceId": blotter.to_string() },
            { "appId": "chart", "instanceId": "nope" },
            { "appId": "stranger" },
            { "appId": "blotter" },
            { "appId": "blotter", "instanceId": blotter.to_string() }
        ]
    }]));
    let in_chart = |instance| IntentChoice {
        intent: "ViewChart".to_owned(),
        label: "View Chart".to_owned(),
        app: app("chart"),
        title: "Chart".to_owned(),
        instance,
    };
    // A running blotter may have added a listener of its own.
    let in_blotter = IntentChoice {
        label: "ViewChart".to_owned(),
        app: app("blotter"),
        title: "Blotter".to_owned(),
        ..in_chart(Some(blotter))
    };
    let expected = [in_chart(None), in_chart(Some(chart)), in_blotter];
    assert_eq!(desk.runtime.intent_choices(&offered), expected);
}

#[test]
fn an_intent_needs_a_name_of_one_to_the_id_length_cap() {
    let desk = desk();
    let chart = desk.runtime.launch_app(&app("chart")).unwrap().to_string();
    let long = "x".repeat(Limit::IdLength.max() + 1);
    let longest = "x".repeat(Limit::IdLength.max());
    for (name, shown) in [("", 0), (long.as_str(), 0), (longest.as_str(), 1)] {
        let apps = [json!({ "appId": "chart", "instanceId": chart })];
        let offered = json!([{ "intent": { "name": name }, "apps": apps }]);
        let choices = desk.runtime.intent_choices(&options(&offered));
        assert_eq!(choices.len(), shown, "{} bytes", name.len());
    }
}

#[test]
fn only_every_app_and_every_windows_worth_of_offers_is_read() {
    let desk = desk();
    let cap = Limit::Apps.max() + Limit::Windows.max();
    let mut apps = vec![json!({ "appId": "stranger" }); cap - 1];
    apps.push(json!({ "appId": "chart" }));
    let read = json!([{ "intent": { "name": "ViewChart" }, "apps": apps }]);
    assert_eq!(desk.runtime.intent_choices(&options(&read)).len(), 1);
    apps.insert(0, json!({ "appId": "stranger" }));
    let unread = json!([{ "intent": { "name": "ViewChart" }, "apps": apps }]);
    assert_eq!(desk.runtime.intent_choices(&options(&unread)), []);
}
