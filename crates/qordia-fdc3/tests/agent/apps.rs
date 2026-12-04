//! App calls: `open`, `findInstances` and `getAppMetadata`.

use core::time::Duration;

use qordia_core::{AppId, InstanceId, Limit};
use qordia_fdc3::{Input, Launch, Rejection};
use serde_json::{Value, json};

use crate::support::{Desk, INSTRUMENT, NOBODY, Sent, instrument, kinds, metadata, request, sent};

fn chart(context: Option<Value>) -> Value {
    let mut payload = json!({ "app": { "appId": "chart" } });
    if let Some(context) = context {
        payload["context"] = context;
    }
    payload
}

/// Adds a context listener. On no particular channel (`null`), it is the kind
/// `fdc3.addContextListener` adds.
fn listen(
    desk: &mut Desk,
    instance: &InstanceId,
    channel: &Value,
    context_type: &Value,
) -> Vec<Sent> {
    let payload = json!({ "channelId": channel, "contextType": context_type });
    desk.post(instance, "addContextListenerRequest", &payload)
}

/// Connects a blotter that opens a chart with an instrument, and starts the chart.
fn chart_opened_with_a_context(desk: &mut Desk) -> (InstanceId, Launch) {
    let blotter = desk.connect("b1", "blotter");
    let launch = desk.open(&blotter, &chart(Some(instrument("AAPL"))));
    let launch = launch.1.unwrap();
    desk.start(&launch);
    (blotter, launch)
}

#[test]
fn find_instances_lists_the_connected_instances_of_an_app() {
    let mut desk = Desk::new();
    let (blotter, _) = desk.blotter_and_chart();
    desk.connect("c2", "chart");
    let mut find = |app: &str| {
        let payload = json!({ "app": { "appId": app } });
        let found = desk.ask(&blotter, "findInstancesRequest", &payload);
        let found = found["payload"]["appIdentifiers"]
            .as_array()
            .unwrap()
            .clone();
        let id = |app: &Value| app["instanceId"].as_str().unwrap().to_owned();
        found.iter().map(id).collect::<Vec<_>>()
    };
    assert_eq!(find("chart"), ["c1", "c2"]);
    assert_eq!(find("news"), NOBODY);
}

#[test]
fn app_metadata_describes_an_app_or_one_of_its_instances() {
    let mut desk = Desk::new();
    let (blotter, _) = desk.blotter_and_chart();
    let mut describe = |app: Value| {
        let found = desk.ask(&blotter, "getAppMetadataRequest", &json!({ "app": app }));
        found["payload"].clone()
    };
    let chart = json!({ "appMetadata": { "appId": "chart", "title": "Chart" } });
    assert_eq!(describe(json!({ "appId": "chart" })), chart);
    let c1 = describe(json!({ "appId": "chart", "instanceId": "c1" }));
    assert_eq!(c1["appMetadata"]["instanceId"], "c1");
    for (app, error) in [
        (json!({ "appId": "news" }), "TargetAppUnavailable"),
        (
            json!({ "appId": "news", "instanceId": "c1" }),
            "TargetAppUnavailable",
        ),
        (
            json!({ "appId": "chart", "instanceId": "b1" }),
            "TargetInstanceUnavailable",
        ),
        (
            json!({ "appId": "chart", "instanceId": "c9" }),
            "TargetInstanceUnavailable",
        ),
    ] {
        assert_eq!(describe(app), json!({ "error": error }));
    }
}

#[test]
fn open_launches_an_instance_and_answers_once_it_connects() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let (sent, launch) = desk.open(&blotter, &chart(None));
    assert_eq!(sent, []);
    let launch = launch.unwrap();
    assert_eq!(launch.app.as_str(), "chart");
    let started = desk.start(&launch);
    assert_eq!(kinds(&started), [("b1", "openResponse")]);
    let opened = json!({ "appId": "chart", "instanceId": launch.instance.as_str() });
    assert_eq!(started[0].1["payload"], json!({ "appIdentifier": opened }));
}

#[test]
fn an_open_context_goes_to_the_first_listener_that_takes_it() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let launch = desk
        .open(&blotter, &chart(Some(instrument("AAPL"))))
        .1
        .unwrap();
    let opened = launch.instance.clone();
    assert_eq!(desk.start(&launch), []);
    // A listener on an app channel, or for another type, does not take it.
    desk.app_channel(&opened, "trades");
    assert_eq!(
        listen(&mut desk, &opened, &json!("trades"), &Value::Null).len(),
        1
    );
    assert_eq!(
        listen(&mut desk, &opened, &Value::Null, &json!("fdc3.contact")).len(),
        1
    );

    let taken = listen(&mut desk, &opened, &Value::Null, &json!(INSTRUMENT));
    let to = opened.as_str();
    let expected = [
        (to, "addContextListenerResponse"),
        ("b1", "openResponse"),
        (to, "broadcastEvent"),
    ];
    assert_eq!(kinds(&taken), expected);
    let event = &taken[2].1["payload"];
    let metadata = metadata("blotter", "b1", event);
    let expected =
        json!({ "channelId": null, "context": instrument("AAPL"), "metadata": metadata });
    assert_eq!(*event, expected);
    // It goes once.
    assert_eq!(
        listen(&mut desk, &opened, &Value::Null, &Value::Null).len(),
        1
    );
}

#[test]
fn open_refuses_unknown_apps_and_bad_contexts() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    for (payload, error) in [
        (json!({ "app": { "appId": "news" } }), "AppNotFound"),
        (chart(Some(json!({ "id": 1 }))), "MalformedContext"),
    ] {
        let (sent, launch) = desk.open(&blotter, &payload);
        assert_eq!(launch, None);
        assert_eq!(kinds(&sent), [("b1", "openResponse")]);
        assert_eq!(sent[0].1["payload"], json!({ "error": error }));
    }
}

#[test]
fn an_open_fails_when_its_app_cannot_start_or_closes_first() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    for context in [None, Some(instrument("AAPL"))] {
        let launch = desk.open(&blotter, &chart(context.clone())).1.unwrap();
        if context.is_some() {
            desk.start(&launch);
        }
        let closed = desk.close(&launch.instance);
        assert_eq!(kinds(&closed), [("b1", "openResponse")]);
        assert_eq!(closed[0].1["payload"], json!({ "error": "ErrorOnLaunch" }));
    }
}

#[test]
fn an_open_times_out_when_the_app_never_takes_its_context() {
    let mut desk = Desk::new();
    let (_, launch) = chart_opened_with_a_context(&mut desk);
    assert_eq!(desk.tick(Duration::from_millis(29_999)), []);
    let late = desk.tick(Duration::from_secs(30));
    assert_eq!(kinds(&late), [("b1", "openResponse")]);
    assert_eq!(late[0].1["payload"], json!({ "error": "AppTimeout" }));
    assert_eq!(
        listen(&mut desk, &launch.instance, &Value::Null, &Value::Null).len(),
        1
    );
}

#[test]
fn an_open_times_out_when_the_app_never_joins() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    desk.open(&blotter, &chart(Some(instrument("AAPL"))));
    let late = desk.tick(Duration::from_secs(30));
    assert_eq!(late[0].1["payload"], json!({ "error": "ApiTimeout" }));
}

#[test]
fn closing_is_answered_only_when_the_window_stays() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let request = request("closeRequest", &json!({})).to_string();
    let outbox = desk.send(&blotter, &request).unwrap();
    assert_eq!(sent(&outbox), []);
    let [close] = outbox.closes() else {
        panic!("{outbox:?}")
    };
    assert_eq!(close.instance, blotter);
    let failed = sent(&desk.handle(Input::CloseFailed(close)).unwrap());
    assert_eq!(kinds(&failed), [("b1", "closeResponse")]);
    assert_eq!(failed[0].1["meta"]["requestUuid"], "r1");
    assert_eq!(failed[0].1["payload"], json!({ "error": "ErrorOnClose" }));
}

#[test]
fn an_open_survives_a_reload_and_its_opener_closing() {
    let mut desk = Desk::new();
    let (blotter, launch) = chart_opened_with_a_context(&mut desk);
    desk.start(&launch);
    assert_eq!(desk.close(&blotter), []);
    let taken = listen(&mut desk, &launch.instance, &Value::Null, &Value::Null);
    let to = launch.instance.as_str();
    let expected = [(to, "addContextListenerResponse"), (to, "broadcastEvent")];
    assert_eq!(kinds(&taken), expected);
}

#[test]
fn opens_waiting_at_once_are_capped() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let launches: Vec<Launch> = (0..Limit::PendingDeliveries.max())
        .filter_map(|_| desk.open(&blotter, &chart(None)).1)
        .collect();
    assert_eq!(launches.len(), Limit::PendingDeliveries.max());
    let (refused, launch) = desk.open(&blotter, &chart(None));
    assert_eq!(launch, None);
    assert_eq!(refused[0].1["payload"], json!({ "error": "ErrorOnLaunch" }));
    // Answering one frees its place.
    desk.start(&launches[0]);
    assert!(desk.open(&blotter, &chart(None)).1.is_some());
}

#[test]
fn a_launch_holds_its_place_under_the_window_cap_and_its_app() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    for n in 1..Limit::Windows.max() - 1 {
        desk.connect(&format!("i{n}"), "blotter");
    }
    let launch = desk.open(&blotter, &chart(None)).1.unwrap();
    let (refused, none) = desk.open(&blotter, &chart(None));
    assert_eq!(none, None);
    assert_eq!(refused[0].1["payload"], json!({ "error": "ErrorOnLaunch" }));
    let connect = |instance: &InstanceId, app: &str| Input::Connected {
        instance: instance.clone(),
        app: AppId::parse(app).unwrap(),
    };
    let late = InstanceId::parse("late").unwrap();
    let full = desk.handle(connect(&late, "blotter")).unwrap_err();
    assert!(matches!(full, Rejection::Limit(_)));
    let impostor = desk
        .handle(connect(&launch.instance, "blotter"))
        .unwrap_err();
    assert!(matches!(impostor, Rejection::OtherApp(..)));
    assert_eq!(kinds(&desk.start(&launch)), [("b1", "openResponse")]);
}
