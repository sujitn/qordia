//! User and app channels: joining, broadcasting, listening and the current context.

use qordia_core::{Classify, ErrorCode, InstanceId, Limit};
use serde_json::{Value, json};

use crate::support::{Desk, INSTRUMENT, NOBODY, Sent, instrument, kinds, metadata};

fn join(desk: &mut Desk, instance: &InstanceId, channel: &str) -> Vec<Sent> {
    desk.post(
        instance,
        "joinUserChannelRequest",
        &json!({ "channelId": channel }),
    )
}

fn listen(desk: &mut Desk, instance: &InstanceId, channel: &Value, context_type: &Value) -> Value {
    let payload = json!({ "channelId": channel, "contextType": context_type });
    desk.answer(instance, "addContextListenerRequest", &payload)
}

fn broadcast(desk: &mut Desk, from: &InstanceId, channel: &str, context: &Value) -> Vec<String> {
    let payload = json!({ "channelId": channel, "context": context });
    let sent = desk.post(from, "broadcastRequest", &payload);
    let (response, events) = sent.split_last().unwrap();
    assert_eq!(response.0, from.as_str());
    assert_eq!(response.1["type"], "broadcastResponse");
    assert_eq!(response.1["payload"], json!({}));
    events.iter().map(|(to, _)| to.clone()).collect()
}

#[test]
fn the_user_channels_are_listed_in_order() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let answer = desk.ask(&blotter, "getUserChannelsRequest", &json!({}));
    let channels = answer["payload"]["userChannels"].as_array().unwrap();
    let ids: Vec<&str> = channels.iter().map(|c| c["id"].as_str().unwrap()).collect();
    let expected: Vec<String> = (1..=8).map(|n| format!("fdc3.channel.{n}")).collect();
    assert_eq!(ids, expected);
    assert_eq!(
        channels[7],
        json!({
            "id": "fdc3.channel.8", "type": "user",
            "displayMetadata": { "name": "Channel 8", "color": "purple", "glyph": "8" }
        })
    );
}

#[test]
fn joining_and_leaving_tell_the_instance_before_answering() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let joined = join(&mut desk, &blotter, "fdc3.channel.2");
    assert_eq!(
        kinds(&joined),
        [
            ("b1", "channelChangedEvent"),
            ("b1", "joinUserChannelResponse")
        ]
    );
    assert_eq!(
        joined[0].1["payload"],
        json!({ "currentChannelId": "fdc3.channel.2" })
    );
    assert_eq!(joined[1].1["payload"], json!({}));
    let current = desk.ask(&blotter, "getCurrentChannelRequest", &json!({}));
    assert_eq!(current["payload"]["channel"]["id"], "fdc3.channel.2");
    assert_eq!(
        current["payload"]["channel"]["displayMetadata"]["color"],
        "orange"
    );

    let left = desk.post(&blotter, "leaveCurrentChannelRequest", &json!({}));
    assert_eq!(
        kinds(&left),
        [
            ("b1", "channelChangedEvent"),
            ("b1", "leaveCurrentChannelResponse")
        ]
    );
    assert_eq!(left[0].1["payload"], json!({ "currentChannelId": null }));
    let current = desk.ask(&blotter, "getCurrentChannelRequest", &json!({}));
    assert_eq!(current["payload"], json!({ "channel": null }));
}

#[test]
fn the_user_puts_an_instance_on_a_channel_and_it_hears_of_it() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let put = desk
        .set_user_channel(&blotter, Some("fdc3.channel.3"))
        .unwrap();
    assert_eq!(kinds(&put), [("b1", "channelChangedEvent")]);
    let on_three = json!({ "currentChannelId": "fdc3.channel.3" });
    assert_eq!(put[0].1["payload"], on_three);
    assert_eq!(desk.agent.user_channel(&blotter), Some("fdc3.channel.3"));
    let taken_off = desk.set_user_channel(&blotter, None).unwrap();
    assert_eq!(
        taken_off[0].1["payload"],
        json!({ "currentChannelId": null })
    );
    let unknown = desk.set_user_channel(&blotter, Some("trades")).unwrap_err();
    assert_eq!(unknown.to_string(), "there is no user channel `trades`");
    assert_eq!(unknown.code(), ErrorCode::NotFound);
}

#[test]
fn a_window_still_loading_starts_on_the_channel_the_user_picked() {
    let mut desk = Desk::new();
    let blotter = InstanceId::parse("b1").unwrap();
    assert_eq!(desk.set_user_channel(&blotter, None).unwrap(), []);
    let picked = desk.set_user_channel(&blotter, Some("fdc3.channel.5"));
    assert_eq!(picked.unwrap(), []);
    assert_eq!(desk.agent.user_channel(&blotter), Some("fdc3.channel.5"));
    desk.connect("b1", "blotter");
    let on = desk.answer(&blotter, "getCurrentChannelRequest", &json!({}));
    assert_eq!(on["channel"]["id"], "fdc3.channel.5");
    desk.close(&blotter);
    assert_eq!(desk.agent.user_channel(&blotter), None);
}

#[test]
fn only_user_channels_can_be_joined() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    desk.app_channel(&blotter, "trades");
    for channel in ["trades", "nope", ""] {
        let payload = json!({ "channelId": channel });
        let refused = desk.error(&blotter, "joinUserChannelRequest", &payload);
        assert_eq!(refused, "NoChannelFound");
    }
}

#[test]
fn a_broadcast_reaches_each_other_listening_instance_once() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    for instance in [&blotter, &chart] {
        join(&mut desk, instance, "fdc3.channel.1");
        listen(&mut desk, instance, &Value::Null, &Value::Null);
    }
    listen(&mut desk, &chart, &Value::Null, &json!(INSTRUMENT));
    let payload = json!({ "channelId": "fdc3.channel.1", "context": instrument("AAPL") });
    let sent = desk.post(&blotter, "broadcastRequest", &payload);
    assert_eq!(
        kinds(&sent),
        [("c1", "broadcastEvent"), ("b1", "broadcastResponse")]
    );
    let event = &sent[0].1["payload"];
    let expected = json!({
        "channelId": "fdc3.channel.1",
        "context": instrument("AAPL"),
        "metadata": metadata("blotter", "b1", event),
    });
    assert_eq!(*event, expected);
    assert!(sent[0].1["meta"]["eventUuid"].is_string());
}

#[test]
fn listeners_hear_only_the_types_they_want() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    join(&mut desk, &chart, "fdc3.channel.1");
    listen(&mut desk, &chart, &Value::Null, &json!("fdc3.contact"));
    let heard = broadcast(&mut desk, &blotter, "fdc3.channel.1", &instrument("AAPL"));
    assert_eq!(heard, NOBODY);
    let contact = json!({ "type": "fdc3.contact", "id": { "email": "a@acme.example" } });
    assert_eq!(
        broadcast(&mut desk, &blotter, "fdc3.channel.1", &contact),
        ["c1"]
    );
}

#[test]
fn a_listener_without_a_channel_follows_its_instance() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    listen(&mut desk, &chart, &Value::Null, &Value::Null);
    let on_one =
        |desk: &mut Desk, ticker| broadcast(desk, &blotter, "fdc3.channel.1", &instrument(ticker));
    assert_eq!(on_one(&mut desk, "A"), NOBODY);
    join(&mut desk, &chart, "fdc3.channel.2");
    assert_eq!(on_one(&mut desk, "B"), NOBODY);
    join(&mut desk, &chart, "fdc3.channel.1");
    assert_eq!(on_one(&mut desk, "C"), ["c1"]);
    desk.post(&chart, "leaveCurrentChannelRequest", &json!({}));
    assert_eq!(on_one(&mut desk, "D"), NOBODY);
}

#[test]
fn app_channel_listeners_hear_their_channel_whatever_the_user_channel() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    let created = desk.ask(
        &blotter,
        "getOrCreateChannelRequest",
        &json!({ "channelId": "trades" }),
    );
    assert_eq!(
        created["payload"],
        json!({ "channel": { "id": "trades", "type": "app" } })
    );
    let listener = listen(&mut desk, &chart, &json!("trades"), &Value::Null);
    join(&mut desk, &chart, "fdc3.channel.1");
    assert_eq!(
        broadcast(&mut desk, &blotter, "trades", &instrument("A")),
        ["c1"]
    );

    // Another instance cannot remove the listener.
    let unsubscribe = json!({ "listenerUUID": listener["listenerUUID"] });
    let answer = desk.ask(&blotter, "contextListenerUnsubscribeRequest", &unsubscribe);
    assert_eq!(answer["payload"], json!({}));
    assert_eq!(
        broadcast(&mut desk, &blotter, "trades", &instrument("B")),
        ["c1"]
    );
    // Nor can an unsubscribe of another kind.
    desk.ask(&chart, "eventListenerUnsubscribeRequest", &unsubscribe);
    assert_eq!(
        broadcast(&mut desk, &blotter, "trades", &instrument("C")),
        ["c1"]
    );
    desk.ask(&chart, "contextListenerUnsubscribeRequest", &unsubscribe);
    assert_eq!(
        broadcast(&mut desk, &blotter, "trades", &instrument("D")),
        NOBODY
    );
}

#[test]
fn the_current_context_is_the_latest_of_each_type_or_null() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let current = |desk: &mut Desk, context_type: Value| {
        let payload = json!({ "channelId": "fdc3.channel.1", "contextType": context_type });
        let answer = desk.answer(&blotter, "getCurrentContextRequest", &payload);
        // FDC3 wants both or neither.
        assert_eq!(answer["context"].is_null(), answer["metadata"].is_null());
        answer["context"].clone()
    };
    assert_eq!(current(&mut desk, Value::Null), Value::Null);
    let contact = json!({ "type": "fdc3.contact", "name": "Ada" });
    broadcast(&mut desk, &blotter, "fdc3.channel.1", &instrument("A"));
    broadcast(&mut desk, &blotter, "fdc3.channel.1", &contact);
    broadcast(&mut desk, &blotter, "fdc3.channel.1", &instrument("B"));
    assert_eq!(current(&mut desk, Value::Null), instrument("B"));
    assert_eq!(current(&mut desk, json!("fdc3.contact")), contact);
    assert_eq!(current(&mut desk, json!("fdc3.order")), Value::Null);
    assert_eq!(current(&mut desk, json!("")), Value::Null);
}

#[test]
fn unknown_channels_and_bad_contexts_get_errors() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let mut error = |kind: &str, payload: Value| desk.error(&blotter, kind, &payload);
    let nope = json!({ "channelId": "nope", "context": instrument("A") });
    assert_eq!(error("broadcastRequest", nope), "NoChannelFound");
    let untyped = json!({ "channelId": "fdc3.channel.1", "context": { "id": 1 } });
    assert_eq!(error("broadcastRequest", untyped), "MalformedContext");
    for channel in ["nope", ""] {
        let listen = json!({ "channelId": channel, "contextType": null });
        assert_eq!(
            error("addContextListenerRequest", listen.clone()),
            "NoChannelFound"
        );
        assert_eq!(error("getCurrentContextRequest", listen), "NoChannelFound");
    }
    let empty = json!({ "channelId": "" });
    assert_eq!(error("getOrCreateChannelRequest", empty), "CreationFailed");
}

#[test]
fn a_listener_lists_from_one_context_type_up_to_the_cap() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let mut listen = |types: usize| {
        let types: Vec<String> = (0..types).map(|n| format!("acme.t{n}")).collect();
        let payload = json!({ "channelId": null, "contextTypes": types });
        desk.answer(&blotter, "addContextListenerRequest", &payload)
    };
    let max = Limit::ContextTypesPerListener.max();
    for listed in [1, max] {
        assert!(listen(listed)["listenerUUID"].is_string(), "{listed}");
    }
    for listed in [0, max + 1] {
        let refused = json!({ "error": "InvalidArguments" });
        assert_eq!(listen(listed), refused, "{listed}");
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "adds hundreds of listeners, slow under Miri; the test step runs it"
)]
fn a_channel_holds_at_most_the_listener_cap() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    desk.app_channel(&blotter, "trades");
    let max = Limit::ListenersPerChannel.max();
    for n in 0..max {
        let instance = if n < max / 2 { &blotter } else { &chart };
        let added = listen(&mut desk, instance, &json!("trades"), &Value::Null);
        assert!(added["listenerUUID"].is_string(), "{added}");
    }
    let refused = listen(&mut desk, &chart, &json!("trades"), &Value::Null);
    assert_eq!(refused, json!({ "error": "CreationFailed" }));
    // Other channels, and listeners that follow the user channel, still have room.
    let follows = listen(&mut desk, &chart, &Value::Null, &Value::Null);
    assert!(follows["listenerUUID"].is_string());
}

#[test]
#[cfg_attr(
    miri,
    ignore = "adds hundreds of listeners, slow under Miri; the test step runs it"
)]
fn the_instance_listener_cap_counts_every_kind() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    for _ in 1..Limit::ListenersPerInstance.max() {
        desk.ask(
            &blotter,
            "addEventListenerRequest",
            &json!({ "type": null, "channelId": null }),
        );
    }
    let last = listen(&mut desk, &blotter, &Value::Null, &Value::Null);
    assert!(last["listenerUUID"].is_string());
    let refused = listen(&mut desk, &blotter, &Value::Null, &Value::Null);
    assert_eq!(refused, json!({ "error": "CreationFailed" }));
    let refused = desk.error(
        &blotter,
        "addEventListenerRequest",
        &json!({ "type": null, "channelId": null }),
    );
    assert_eq!(refused, "CreationFailed");
    let channel = desk.ask(&blotter, "createPrivateChannelRequest", &json!({}));
    let id = &channel["payload"]["privateChannel"]["id"];
    let payload = json!({ "privateChannelId": id, "listenerType": null });
    let refused = desk.error(&blotter, "privateChannelAddEventListenerRequest", &payload);
    assert_eq!(refused, "CreationFailed");
    // FDC3 has no error for an intent listener over the cap; this is the nearest.
    let intent = json!({ "intent": "ViewChart" });
    let refused = desk.error(&blotter, "addIntentListenerRequest", &intent);
    assert_eq!(refused, "IntentDeliveryFailed");
}
