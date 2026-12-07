//! What the agent shows a developer: its channels with their contexts, and its instances with
//! their listeners.

use qordia_core::{InstanceId, Limit};
use qordia_fdc3::Input;
use serde_json::{Value, json};

use crate::channels::join;
use crate::support::{Desk, INSTRUMENT, instrument};
use crate::workspace::broadcast;

#[test]
fn channels_show_their_contexts_and_members() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    join(&mut desk, &blotter, "fdc3.channel.2");
    broadcast(&mut desk, &blotter, "fdc3.channel.2", &instrument("AAPL"));
    desk.app_channel(&blotter, "trades");
    let private = desk.ask(&blotter, "createPrivateChannelRequest", &json!({}));
    let private = private["payload"]["privateChannel"]["id"].as_str().unwrap();

    let channels = json!(desk.agent.inspect_channels());
    let ids: Vec<&str> = channels
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 10, "{ids:?}");
    assert_eq!(ids[..2], ["fdc3.channel.1", "fdc3.channel.2"]);
    let second = &channels[1];
    assert_eq!(second["type"], "user");
    assert_eq!(second["contexts"][0]["context"], instrument("AAPL"));
    assert_eq!(
        second["contexts"][0]["metadata"]["source"]["instanceId"],
        "b1"
    );
    let made = |id: &str| {
        channels
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .unwrap()
    };
    assert_eq!(made("trades")["type"], "app");
    assert_eq!(made(private)["type"], "private");
    assert_eq!(made(private)["members"], json!(["b1"]));
}

#[test]
fn instances_show_their_user_channel_and_listeners() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    join(&mut desk, &blotter, "fdc3.channel.2");
    let listen = json!({ "channelId": null, "contextType": INSTRUMENT });
    desk.ask(&chart, "addContextListenerRequest", &listen);
    let intent = json!({ "intent": "ViewChart", "contextTypes": [INSTRUMENT] });
    desk.ask(&chart, "addIntentListenerRequest", &intent);
    let event = json!({ "type": null, "channelId": null });
    desk.ask(&chart, "addEventListenerRequest", &event);
    let instances = json!(desk.agent.inspect_instances());
    assert_eq!(instances[0]["appId"], "blotter");
    assert_eq!(instances[0]["channel"], "fdc3.channel.2");
    assert_eq!(instances[0]["listeners"], json!([]));
    let mut listeners: Vec<Value> = instances[1]["listeners"].as_array().unwrap().clone();
    listeners.sort_by_key(|l| l["kind"].to_string());
    assert_eq!(
        listeners,
        [
            json!({ "kind": "context", "channel": null, "intent": null, "event": null,
                "contextTypes": [INSTRUMENT] }),
            json!({ "kind": "event", "channel": null, "intent": null, "event": null,
                "contextTypes": [] }),
            json!({ "kind": "intent", "channel": null, "intent": "ViewChart", "event": null,
                "contextTypes": [INSTRUMENT] }),
        ]
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "sends 1 MiB contexts, slow under Miri; the test step runs it"
)]
fn contexts_past_the_cap_keep_their_type_size_and_source() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let most = Limit::InspectedContextBytes.max() * 3 / 5;
    let said = |desk: &mut Desk, from: &InstanceId, channel: &str| {
        let payload = json!({ "channelId": channel, "context": { "type": "fdc3.note" },
            "metadata": { "custom": "x".repeat(most) } });
        desk.post(from, "broadcastRequest", &payload);
    };
    said(&mut desk, &blotter, "fdc3.channel.1");
    said(&mut desk, &blotter, "fdc3.channel.2");
    broadcast(&mut desk, &blotter, "fdc3.channel.3", &instrument("AAPL"));
    let channels = json!(desk.agent.inspect_channels());
    let context = |at: usize| &channels[at]["contexts"][0];
    assert_eq!(context(0)["context"]["type"], "fdc3.note");
    assert!(context(0)["metadata"]["custom"].is_string());
    assert_eq!(context(1)["context"], Value::Null);
    assert_eq!(context(1)["type"], "fdc3.note");
    assert!(context(1)["bytes"].as_u64().unwrap() > most as u64);
    let metadata = context(1)["metadata"].as_object().unwrap();
    let mut kept: Vec<&str> = metadata.keys().map(String::as_str).collect();
    kept.sort_unstable();
    assert_eq!(kept, ["source", "timestamp", "traceId"]);
    // A smaller one after it still fits.
    assert_eq!(context(2)["context"], instrument("AAPL"));
}

#[test]
fn an_instance_is_connected_until_it_disconnects() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    assert!(desk.agent.is_connected(&blotter));
    let gone = Input::Disconnected { instance: &blotter };
    desk.handle(gone).unwrap();
    assert!(!desk.agent.is_connected(&blotter));
    assert!(
        !desk
            .agent
            .is_connected(&InstanceId::parse("nobody").unwrap())
    );
}
