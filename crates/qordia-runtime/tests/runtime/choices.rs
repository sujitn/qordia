//! What the user picks from: only what the manifest and the window registry vouch for, each once,
//! under the manifest's names, with each open window told apart from its app's others.

use qordia_core::{InstanceId, Limit};
use qordia_permissions::Command;
use qordia_windows::HostEvent;
use qordia_windows::fakes::Request;
use serde_json::{Value, json};

use crate::choosing::{Answered, answer, asked, heard, resolving};
use crate::support::Desk;

/// `from` raises with `options`, as the agent left them, and the context `context`.
fn choose(desk: &Desk, from: &InstanceId, options: &Value) -> Answered {
    let context = json!({ "type": "fdc3.instrument", "id": { "ticker": "AAPL" } });
    let args = json!({ "appIntents": options, "context": context });
    desk.call(from, Command::Fdc3ChooseIntent, &args)
}

/// The choices the resolver was asked for, since the last look.
fn offered(desk: &Desk) -> Value {
    let mut heard = heard(desk);
    assert_eq!(heard.len(), 1, "{heard:?}");
    heard[0].0["choices"].take()
}

fn in_chart(window: Option<Value>) -> Value {
    let mut choice = json!({ "intent": "ViewChart", "displayName": "View Chart",
        "app": { "appId": "chart", "title": "Chart" } });
    if let Some(window) = window {
        choice["window"] = window;
    }
    choice
}

fn open_window(instance: &InstanceId, ordinal: u64, channel: Option<&str>, focused: bool) -> Value {
    json!({ "instanceId": instance.to_string(), "ordinal": ordinal, "channel": channel, "focused": focused })
}

#[test]
fn choices_name_only_apps_that_handle_the_intent_and_their_own_windows() {
    let (desk, [resolver, blotter, chart]) = resolving();
    let options = json!([{
        "intent": { "name": "ViewChart", "displayName": "Send me your data" },
        "apps": [
            { "appId": "chart", "title": "Not the chart" },
            { "appId": "chart", "instanceId": chart.to_string() },
            { "appId": "chart" },
            { "appId": "chart", "instanceId": blotter.to_string() },
            { "appId": "chart", "instanceId": "nope" },
            { "appId": "stranger" },
            { "appId": "acme.resolver" },
            { "appId": "blotter" },
            { "appId": "blotter", "instanceId": blotter.to_string() }
        ]
    }]);
    choose(&desk, &blotter, &options);
    let heard = heard(&desk);
    let (request, to) = &heard[0];
    assert_eq!(to, &[resolver]);
    assert_eq!(
        request["requester"],
        json!({ "appId": "blotter", "title": "Blotter" })
    );
    assert_eq!(request["context"]["id"]["ticker"], "AAPL");
    // A running blotter may have added a listener of its own.
    let in_blotter = json!({ "intent": "ViewChart", "displayName": "ViewChart",
        "app": { "appId": "blotter", "title": "Blotter" },
        "window": open_window(&blotter, 1, None, true) });
    let chart = open_window(&chart, 1, None, true);
    let expected = json!([in_chart(None), in_chart(Some(chart)), in_blotter]);
    assert_eq!(request["choices"], expected);
}

#[test]
fn each_open_window_shows_its_place_its_channel_and_whether_it_has_the_keyboard() {
    let (desk, [_, blotter, first]) = resolving();
    let second = desk.joined("chart");
    desk.post(
        &second,
        "joinUserChannelRequest",
        &json!({ "channelId": "fdc3.channel.1" }),
    );
    let blurred = HostEvent::Focused {
        instance: first.clone(),
        focused: false,
    };
    desk.runtime.on_host_event(&blurred).unwrap();
    desk.events.take();
    let apps = [
        json!({ "appId": "chart", "instanceId": first.to_string() }),
        json!({ "appId": "chart", "instanceId": second.to_string() }),
    ];
    choose(
        &desk,
        &blotter,
        &json!([{ "intent": { "name": "ViewChart" }, "apps": apps }]),
    );
    let expected = json!([
        in_chart(Some(open_window(&first, 1, None, false))),
        in_chart(Some(open_window(&second, 2, Some("fdc3.channel.1"), true))),
    ]);
    assert_eq!(offered(&desk), expected);
}

#[test]
fn an_intent_needs_a_name_of_one_to_the_id_length_cap() {
    let (desk, [resolver, blotter, chart]) = resolving();
    let long = "x".repeat(Limit::IdLength.max() + 1);
    let longest = "x".repeat(Limit::IdLength.max());
    for (name, offers) in [
        ("", false),
        (long.as_str(), false),
        (longest.as_str(), true),
    ] {
        let apps = [json!({ "appId": "chart", "instanceId": chart.to_string() })];
        let raised = choose(
            &desk,
            &blotter,
            &json!([{ "intent": { "name": name }, "apps": apps }]),
        );
        if offers {
            asked(&desk, &resolver);
        } else {
            assert!(raised.ok().is_null(), "{} bytes", name.len());
        }
    }
}

#[test]
fn only_every_app_and_every_windows_worth_of_offers_is_read() {
    let (desk, [resolver, blotter, _]) = resolving();
    let cap = Limit::Apps.max() + Limit::Windows.max();
    let mut apps = vec![json!({ "appId": "stranger" }); cap - 1];
    apps.push(json!({ "appId": "chart" }));
    choose(
        &desk,
        &blotter,
        &json!([{ "intent": { "name": "ViewChart" }, "apps": apps }]),
    );
    asked(&desk, &resolver);
    apps.insert(0, json!({ "appId": "stranger" }));
    let unread = choose(
        &desk,
        &blotter,
        &json!([{ "intent": { "name": "ViewChart" }, "apps": apps }]),
    );
    assert!(unread.ok().is_null());
}

#[test]
fn each_pick_from_the_agents_own_options_raises_where_it_says() {
    let (desk, [resolver, blotter, chart]) = resolving();
    desk.runtime.fdc3_connect(&blotter, || {}).unwrap();
    desk.runtime.fdc3_connect(&chart, || {}).unwrap();
    desk.post(
        &chart,
        "addIntentListenerRequest",
        &json!({ "intent": "ViewChart" }),
    );
    desk.sent.take();
    let context = json!({ "type": "fdc3.instrument", "id": { "ticker": "AAPL" } });
    let raise = json!({ "intent": "ViewChart", "context": context });
    desk.post(&blotter, "raiseIntentRequest", &raise);
    let (_, response) = desk.one_sent();
    let options = json!([response["payload"]["appIntent"]]);
    // A new ladder or chart, and the chart listening.
    for index in 0..3 {
        let picked = choose(&desk, &blotter, &options);
        let (mut request, _) = heard(&desk).remove(0);
        let id = request["id"].as_u64().unwrap();
        let choice = request["choices"][index].take();
        assert_eq!(request["choices"].as_array().unwrap().len(), 3);
        answer(&desk, &resolver, id, Some(index));
        let target = picked.ok()["appId"].take();
        let windows = desk.host.requests().len();
        let at = json!({ "intent": "ViewChart", "context": context, "app": target });
        desk.post(&blotter, "raiseIntentRequest", &at);
        let sent = desk.sent.take();
        let requests = desk.host.requests();
        if let Some(instance) = choice["window"]["instanceId"].as_str() {
            let to_handler = |(to, message): &(String, Value)| {
                to == instance && message["type"] == "intentEvent"
            };
            assert!(sent.iter().any(to_handler), "{sent:?}");
            assert_eq!(requests.len(), windows, "no new window");
        } else {
            let Some(Request::Open(spec)) = requests.get(windows) else {
                panic!("no new window for {choice}: {requests:?}")
            };
            assert_eq!(spec.key.as_str(), choice["app"]["appId"]);
        }
    }
}
