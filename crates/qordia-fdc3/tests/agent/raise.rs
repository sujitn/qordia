//! Raising intents: where they go, the options to choose from, waiting for a handler, and
//! results.

use core::time::Duration;

use qordia_core::{AppId, InstanceId, Limit};
use qordia_fdc3::Launch;
use serde_json::{Value, json};

use crate::support::{Desk, Sent, apps, instrument, kinds};

/// Raises `intent` with an instrument at `target` (none when null), and returns what the
/// agent sent.
fn raise(desk: &mut Desk, from: &InstanceId, intent: &str, target: &Value) -> Vec<Sent> {
    desk.raise(from, Some(intent), &instrument("AAPL"), target)
        .0
}

/// Raises `intent` with an instrument at the app `app`, and returns the instance launched.
fn raise_at_app(desk: &mut Desk, from: &InstanceId, intent: &str, app: &str) -> Launch {
    let target = json!({ "appId": app });
    let (_, launch) = desk.raise(from, Some(intent), &instrument("AAPL"), &target);
    launch.unwrap()
}

fn listen_for(desk: &mut Desk, instance: &InstanceId, intent: &str) -> Vec<Sent> {
    let payload = json!({ "intent": intent });
    desk.post(instance, "addIntentListenerRequest", &payload)
}

/// `handler`'s result for the intent event `event`, and what the agent sent.
fn give_result(desk: &mut Desk, handler: &InstanceId, event: &Value, result: &Value) -> Vec<Sent> {
    let payload = json!({
        "intentEventUuid": event["meta"]["eventUuid"],
        "raiseIntentRequestUuid": "r1",
        "intentResult": result,
    });
    desk.post(handler, "intentResultRequest", &payload)
}

fn error(sent: &[Sent]) -> &Value {
    &sent[0].1["payload"]["error"]
}

/// Connects a blotter and a chart listening for `ViewAnalysis`, and raises it from the
/// blotter. Returns them and the intent event the chart got.
fn analysis_raised(desk: &mut Desk) -> (InstanceId, InstanceId, Value) {
    let (blotter, chart) = desk.blotter_and_chart();
    listen_for(desk, &chart, "ViewAnalysis");
    let sent = raise(desk, &blotter, "ViewAnalysis", &Value::Null);
    let expected = [("c1", "intentEvent"), ("b1", "raiseIntentResponse")];
    assert_eq!(kinds(&sent), expected);
    let origin = json!({ "appId": "blotter", "instanceId": "b1" });
    let event = json!({ "intent": "ViewAnalysis", "context": instrument("AAPL"),
        "originatingApp": origin, "raiseIntentRequestUuid": "r1" });
    assert_eq!(sent[0].1["payload"], event);
    let source = json!({ "appId": "chart", "instanceId": "c1" });
    let resolution = json!({ "intentResolution": { "intent": "ViewAnalysis", "source": source } });
    assert_eq!(sent[1].1["payload"], resolution);
    (blotter, chart, sent[0].1.clone())
}

#[test]
fn an_intent_one_instance_handles_goes_to_it_and_its_result_back() {
    let mut desk = Desk::new();
    let (_, chart, event) = analysis_raised(&mut desk);
    let result = json!({ "context": instrument("MSFT") });
    let paid = give_result(&mut desk, &chart, &event, &result);
    let expected = [
        ("b1", "raiseIntentResultResponse"),
        ("c1", "intentResultResponse"),
    ];
    assert_eq!(kinds(&paid), expected);
    assert_eq!(paid[0].1["payload"], json!({ "intentResult": result }));
    assert_eq!(paid[0].1["meta"]["requestUuid"], "r1");
    // A result goes once.
    let again = give_result(&mut desk, &chart, &event, &json!({}));
    assert_eq!(kinds(&again), [("c1", "intentResultResponse")]);
}

#[test]
fn only_the_handler_gives_the_result() {
    let mut desk = Desk::new();
    let (_, _, event) = analysis_raised(&mut desk);
    let stranger = desk.connect("x1", "heatmap");
    let spoofed = give_result(&mut desk, &stranger, &event, &json!({}));
    assert_eq!(kinds(&spoofed), [("x1", "intentResultResponse")]);
}

#[test]
fn an_intent_several_apps_handle_offers_the_choice() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    listen_for(&mut desk, &chart, "ViewChart");
    let sent = raise(&mut desk, &blotter, "ViewChart", &Value::Null);
    assert_eq!(kinds(&sent), [("b1", "raiseIntentResponse")]);
    let options = &sent[0].1["payload"]["appIntent"];
    assert_eq!(apps(options), ["heatmap", "chart", "chart/c1"]);
}

#[test]
fn one_app_launches_when_none_runs_and_offers_its_instances_when_several_do() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let (sent, launch) = desk.raise(
        &blotter,
        Some("ViewAnalysis"),
        &instrument("AAPL"),
        &Value::Null,
    );
    assert_eq!(sent, []);
    let launch = launch.unwrap();
    assert_eq!(launch.app.as_str(), "chart");
    assert_eq!(desk.start(&launch), []);
    let to = launch.instance.as_str();
    let expected = [
        (to, "addIntentListenerResponse"),
        (to, "intentEvent"),
        ("b1", "raiseIntentResponse"),
    ];
    assert_eq!(
        kinds(&listen_for(&mut desk, &launch.instance, "ViewAnalysis")),
        expected
    );

    let other = desk.connect("c2", "chart");
    listen_for(&mut desk, &other, "ViewAnalysis");
    let sent = raise(&mut desk, &blotter, "ViewAnalysis", &Value::Null);
    let options = apps(&sent[0].1["payload"]["appIntent"]);
    assert_eq!(
        options,
        ["chart", format!("chart/{to}").as_str(), "chart/c2"]
    );
}

#[test]
fn a_targeted_raise_goes_to_its_target_or_fails() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    listen_for(&mut desk, &chart, "ViewChart");
    let at = |app: &str, instance: &str| json!({ "appId": app, "instanceId": instance });
    for (intent, target, failure) in [
        (
            "ViewChart",
            json!({ "appId": "news" }),
            "TargetAppUnavailable",
        ),
        ("ViewChart", at("news", "c1"), "TargetAppUnavailable"),
        ("ViewChart", at("chart", "c9"), "TargetInstanceUnavailable"),
        (
            "ViewChart",
            at("heatmap", "c1"),
            "TargetInstanceUnavailable",
        ),
        ("ViewChart", json!({ "appId": "blotter" }), "NoAppsFound"),
        ("ViewOrders", at("chart", "c1"), "NoAppsFound"),
    ] {
        let sent = raise(&mut desk, &blotter, intent, &target);
        assert_eq!(error(&sent), failure, "{target}");
    }
    let news = json!({ "appId": "news" });
    let (sent, _) = desk.raise(&blotter, Some("ViewChart"), &json!({ "id": 1 }), &news);
    assert_eq!(error(&sent), "MalformedContext");
}

#[test]
fn a_targeted_raise_goes_to_its_instance_or_a_new_one() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    listen_for(&mut desk, &chart, "ViewChart");
    let at_c1 = json!({ "appId": "chart", "instanceId": "c1" });
    let sent = raise(&mut desk, &blotter, "ViewChart", &at_c1);
    assert_eq!(
        kinds(&sent),
        [("c1", "intentEvent"), ("b1", "raiseIntentResponse")]
    );
    // An instance whose app handles the intent gets it once it listens.
    assert_eq!(raise(&mut desk, &blotter, "ViewAnalysis", &at_c1), []);
    let listened = listen_for(&mut desk, &chart, "ViewAnalysis");
    let expected = [
        ("c1", "addIntentListenerResponse"),
        ("c1", "intentEvent"),
        ("b1", "raiseIntentResponse"),
    ];
    assert_eq!(kinds(&listened), expected);
    // An app with no instance named gets a new one, even with one running.
    let launch = raise_at_app(&mut desk, &blotter, "ViewChart", "chart");
    assert_eq!(launch.app.as_str(), "chart");
}

#[test]
fn a_raise_fails_when_its_handler_never_listens_or_closes() {
    let mut desk = Desk::new();
    let (blotter, _) = desk.blotter_and_chart();
    let at_c1 = json!({ "appId": "chart", "instanceId": "c1" });
    raise(&mut desk, &blotter, "ViewAnalysis", &at_c1);
    assert_eq!(desk.tick(Duration::from_millis(29_999)), []);
    assert_eq!(
        error(&desk.tick(Duration::from_secs(30))),
        "IntentDeliveryFailed"
    );
    let launch = raise_at_app(&mut desk, &blotter, "ViewAnalysis", "chart");
    let closed = desk.close(&launch.instance);
    assert_eq!(kinds(&closed), [("b1", "raiseIntentResponse")]);
    assert_eq!(error(&closed), "IntentDeliveryFailed");
}

#[test]
fn what_an_app_asked_for_goes_on_unanswered_once_it_goes() {
    for reload in [false, true] {
        let mut desk = Desk::new();
        let (blotter, chart) = desk.blotter_and_chart();
        let at_c1 = json!({ "appId": "chart", "instanceId": "c1" });
        raise(&mut desk, &blotter, "ViewAnalysis", &at_c1);
        let open = json!({ "app": { "appId": "chart" }, "context": instrument("AAPL") });
        let launch = desk.open(&blotter, &open).1.unwrap();
        if reload {
            desk.connect("b1", "blotter");
        } else {
            desk.close(&blotter);
        }
        let listened = listen_for(&mut desk, &chart, "ViewAnalysis");
        let expected = [("c1", "addIntentListenerResponse"), ("c1", "intentEvent")];
        assert_eq!(kinds(&listened), expected);
        let paid = give_result(&mut desk, &chart, &listened[1].1, &json!({}));
        assert_eq!(kinds(&paid), [("c1", "intentResultResponse")]);
        assert_eq!(desk.start(&launch), []);
        let any = json!({ "channelId": null, "contextType": null });
        let taken = desk.post(&launch.instance, "addContextListenerRequest", &any);
        let to = launch.instance.as_str();
        let expected = [(to, "addContextListenerResponse"), (to, "broadcastEvent")];
        assert_eq!(kinds(&taken), expected);
    }
}

#[test]
fn a_result_fails_when_its_handler_goes_or_takes_too_long() {
    for reload in [false, true] {
        let mut desk = Desk::new();
        let (_, chart, _) = analysis_raised(&mut desk);
        let gone = if reload {
            let app = AppId::parse("chart").unwrap();
            desk.start(&Launch {
                instance: chart,
                app,
            })
        } else {
            desk.close(&chart)
        };
        assert_eq!(kinds(&gone), [("b1", "raiseIntentResultResponse")]);
        assert_eq!(error(&gone), "NoResultReturned");
    }
    let mut desk = Desk::new();
    analysis_raised(&mut desk);
    assert_eq!(desk.tick(Duration::from_millis(599_999)), []);
    assert_eq!(
        error(&desk.tick(Duration::from_secs(600))),
        "NoResultReturned"
    );
    // Nothing is owed to a raiser that is gone.
    let mut desk = Desk::new();
    let (blotter, chart, event) = analysis_raised(&mut desk);
    desk.close(&blotter);
    let paid = give_result(&mut desk, &chart, &event, &json!({}));
    assert_eq!(kinds(&paid), [("c1", "intentResultResponse")]);
}

#[test]
fn a_private_channel_result_admits_the_raiser() {
    let mut desk = Desk::new();
    let (blotter, chart, event) = analysis_raised(&mut desk);
    let created = desk.answer(&chart, "createPrivateChannelRequest", &json!({}));
    let channel = created["privateChannel"].clone();
    let on_it = json!({ "channelId": channel["id"], "contextType": null });
    let refused = desk.error(&blotter, "addContextListenerRequest", &on_it);
    assert_eq!(refused, "AccessDenied");
    give_result(&mut desk, &chart, &event, &json!({ "channel": channel }));
    let added = desk.answer(&blotter, "addContextListenerRequest", &on_it);
    assert!(added["listenerUUID"].is_string(), "{added}");
}

#[test]
fn raise_for_context_offers_every_intent_or_goes_where_one_leads() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let (sent, _) = desk.raise(&blotter, None, &instrument("AAPL"), &Value::Null);
    let options = sent[0].1["payload"]["appIntents"]
        .as_array()
        .unwrap()
        .clone();
    let names: Vec<_> = options
        .iter()
        .map(|o| o["intent"]["name"].clone())
        .collect();
    assert_eq!(names, ["ViewOrders", "ViewChart", "ViewAnalysis"]);
    let portfolio = json!({ "type": "fdc3.portfolio" });
    let (_, launch) = desk.raise(&blotter, None, &portfolio, &Value::Null);
    assert_eq!(launch.unwrap().app.as_str(), "heatmap");
    let contact = json!({ "type": "fdc3.contact" });
    let (sent, _) = desk.raise(&blotter, None, &contact, &Value::Null);
    assert_eq!(error(&sent), "NoAppsFound");
    // At an app, the first intent it declares for the context.
    let chart = json!({ "appId": "chart" });
    let (_, launch) = desk.raise(&blotter, None, &instrument("AAPL"), &chart);
    let launch = launch.unwrap();
    desk.start(&launch);
    let listened = listen_for(&mut desk, &launch.instance, "ViewChart");
    assert_eq!(listened[2].1["type"], "raiseIntentForContextResponse");
    let resolution = &listened[2].1["payload"]["intentResolution"];
    assert_eq!(resolution["intent"], "ViewChart");
}

#[test]
fn raises_share_the_wait_cap_with_opens() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let open = json!({ "app": { "appId": "chart" } });
    for _ in 0..Limit::PendingDeliveries.max() {
        assert!(desk.open(&blotter, &open).1.is_some());
    }
    let sent = raise(&mut desk, &blotter, "ViewAnalysis", &Value::Null);
    assert_eq!(error(&sent), "IntentDeliveryFailed");
}

#[test]
#[cfg_attr(
    miri,
    ignore = "delivers hundreds of intents, slow under Miri; the test step runs it"
)]
fn results_owed_at_once_are_capped() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    listen_for(&mut desk, &chart, "ViewAnalysis");
    for _ in 0..Limit::PendingResults.max() {
        let sent = raise(&mut desk, &blotter, "ViewAnalysis", &Value::Null);
        assert_eq!(sent[0].1["type"], "intentEvent");
    }
    let refused = raise(&mut desk, &blotter, "ViewAnalysis", &Value::Null);
    assert_eq!(error(&refused), "IntentDeliveryFailed");
}
