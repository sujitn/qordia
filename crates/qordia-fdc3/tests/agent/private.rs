//! Private channels as one instance sees them. Only intent results hand a private channel to
//! another instance; the agent's unit tests cover two members.

use qordia_core::InstanceId;
use serde_json::{Value, json};

use crate::support::Desk;

fn create(desk: &mut Desk, instance: &InstanceId) -> Value {
    let created = desk.ask(instance, "createPrivateChannelRequest", &json!({}));
    let channel = created["payload"]["privateChannel"].clone();
    assert_eq!(channel["type"], "private", "{created}");
    channel["id"].clone()
}

fn reading(id: &Value) -> Value {
    json!({ "channelId": id, "contextType": null })
}

#[test]
fn a_private_channel_is_its_creators_alone() {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    let id = create(&mut desk, &blotter);
    let context = json!({ "type": "fdc3.instrument" });
    let broadcast = json!({ "channelId": id, "context": context });
    let watch = json!({ "privateChannelId": id, "listenerType": null });
    for (kind, payload) in [
        ("broadcastRequest", &broadcast),
        ("addContextListenerRequest", &reading(&id)),
        ("getCurrentContextRequest", &reading(&id)),
        ("privateChannelAddEventListenerRequest", &watch),
        ("getOrCreateChannelRequest", &json!({ "channelId": id })),
    ] {
        assert_eq!(desk.error(&chart, kind, payload), "AccessDenied", "{kind}");
    }
    desk.ask(&blotter, "broadcastRequest", &broadcast);
    let current = desk.ask(&blotter, "getCurrentContextRequest", &reading(&id));
    assert_eq!(current["payload"], json!({ "context": context }));
    let watched = desk.ask(&blotter, "privateChannelAddEventListenerRequest", &watch);
    assert!(watched["payload"]["listenerUUID"].is_string(), "{watched}");
    // Even the creator cannot take it as an app channel.
    let taken = desk.error(
        &blotter,
        "getOrCreateChannelRequest",
        &json!({ "channelId": id }),
    );
    assert_eq!(taken, "AccessDenied");
}

#[test]
fn event_listeners_need_a_private_channel() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    desk.app_channel(&blotter, "trades");
    for id in ["trades", "fdc3.channel.1", "nope"] {
        let watch = json!({ "privateChannelId": id, "listenerType": "addContextListener" });
        let refused = desk.error(&blotter, "privateChannelAddEventListenerRequest", &watch);
        assert_eq!(refused, "NoChannelFound", "{id}");
    }
}

#[test]
fn a_private_channel_goes_when_its_creator_leaves_it() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let id = create(&mut desk, &blotter);
    let leave = json!({ "channelId": id });
    let left = desk.ask(&blotter, "privateChannelDisconnectRequest", &leave);
    assert_eq!(left["payload"], json!({}));
    let gone = desk.error(&blotter, "getCurrentContextRequest", &reading(&id));
    assert_eq!(gone, "NoChannelFound");
    // Leaving a channel it is not in changes nothing.
    let left = desk.ask(&blotter, "privateChannelDisconnectRequest", &leave);
    assert_eq!(left["payload"], json!({}));

    let id = create(&mut desk, &blotter);
    assert_eq!(desk.close(&blotter), []);
    let blotter = desk.connect("b1", "blotter");
    let gone = desk.error(&blotter, "getCurrentContextRequest", &reading(&id));
    assert_eq!(gone, "NoChannelFound");
}

#[test]
fn a_reload_leaves_private_channels_like_a_close() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let id = create(&mut desk, &blotter);
    desk.connect("b1", "blotter");
    let gone = desk.error(&blotter, "getCurrentContextRequest", &reading(&id));
    assert_eq!(gone, "NoChannelFound");
}
