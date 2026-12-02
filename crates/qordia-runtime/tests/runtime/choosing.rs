//! What the resolver may show: only what the manifest and the window registry vouch for.

use qordia_core::Limit;
use qordia_runtime::IntentChoice;
use qordia_types::fdc3::AppIntent;
use qordia_windows::fakes::Request;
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

#[test]
fn each_choice_from_the_agents_own_options_raises_where_it_says() {
    let desk = desk();
    let blotter = desk.joined("blotter");
    let chart = desk.joined("chart");
    desk.post(
        &chart,
        "addIntentListenerRequest",
        &json!({ "intent": "ViewChart" }),
    );
    desk.sent.take();
    let context = json!({ "type": "fdc3.instrument", "id": { "ticker": "AAPL" } });
    let raise = json!({ "intent": "ViewChart", "context": context });
    desk.post(&blotter, "raiseIntentRequest", &raise);
    let (_, answer) = desk.one_sent();
    let offered = options(&json!([answer["payload"]["appIntent"]]));

    let mut choices = desk.runtime.intent_choices(&offered);
    choices.sort();
    let shown: Vec<_> = choices
        .iter()
        .map(|c| (c.title.as_str(), c.label.as_str(), c.instance.is_some()))
        .collect();
    let expected = [
        ("Price Ladder", "Show Ladder", false),
        ("Chart", "View Chart", false),
        ("Chart", "View Chart", true),
    ];
    assert_eq!(shown, expected);

    for choice in choices {
        let windows = desk.host.requests().len();
        let at = json!({ "intent": choice.intent, "context": context, "app": choice.target() });
        desk.post(&blotter, "raiseIntentRequest", &at);
        let sent = desk.sent.take();
        let requests = desk.host.requests();
        if let Some(instance) = choice.instance {
            let to_handler = |(to, message): &(String, Value)| {
                *to == instance.to_string() && message["type"] == "intentEvent"
            };
            assert!(sent.iter().any(to_handler), "{sent:?}");
            assert_eq!(requests.len(), windows, "no new window");
        } else {
            let Some(Request::Open(spec)) = requests.get(windows) else {
                panic!("no new window for {}: {requests:?}", choice.app)
            };
            assert_eq!(spec.key.as_str(), choice.app.as_str());
        }
    }
}
