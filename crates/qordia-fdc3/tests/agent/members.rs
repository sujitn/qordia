//! Private channels with two members: a chart that created one, and a blotter it handed the
//! channel to as the result of an intent the blotter raised.

use qordia_core::{AppId, InstanceId};
use qordia_fdc3::Launch;
use serde_json::{Value, json};

use crate::support::{Desk, Sent, instrument, kinds};

struct Members {
    desk: Desk,
    /// The channel's id.
    id: Value,
}

impl Members {
    /// The chart `c1` and the blotter `b1`, both members of the chart's private channel.
    fn new() -> (Self, InstanceId, InstanceId) {
        let mut desk = Desk::new();
        let (blotter, chart) = desk.blotter_and_chart();
        let intent = json!({ "intent": "ViewAnalysis" });
        desk.post(&chart, "addIntentListenerRequest", &intent);
        let raised = desk.raise(
            &blotter,
            Some("ViewAnalysis"),
            &instrument("AAPL"),
            &Value::Null,
        );
        let created = desk.answer(&chart, "createPrivateChannelRequest", &json!({}));
        let channel = &created["privateChannel"];
        desk.give_result(&chart, &raised.0[0].1, &json!({ "channel": channel }));
        let id = channel["id"].clone();
        (Self { desk, id }, chart, blotter)
    }

    fn listen(&mut self, from: &InstanceId, context_type: &Value) -> Vec<Sent> {
        let payload = json!({ "channelId": self.id, "contextType": context_type });
        self.desk.post(from, "addContextListenerRequest", &payload)
    }

    fn watch(&mut self, from: &InstanceId, event: &Value) -> Vec<Sent> {
        let payload = json!({ "privateChannelId": self.id, "listenerType": event });
        self.desk
            .post(from, "privateChannelAddEventListenerRequest", &payload)
    }

    fn leave(&mut self, from: &InstanceId) -> Vec<Sent> {
        let payload = json!({ "channelId": self.id });
        self.desk
            .post(from, "privateChannelDisconnectRequest", &payload)
    }

    /// The error `from` gets reading the channel's context, or null when it can.
    fn error(&mut self, from: &InstanceId) -> Value {
        let payload = json!({ "channelId": self.id, "contextType": null });
        self.desk.error(from, "getCurrentContextRequest", &payload)
    }
}

#[test]
fn members_hear_of_each_other_adding_and_removing_context_listeners() {
    let (mut members, chart, blotter) = Members::new();
    members.watch(&blotter, &Value::Null);
    let added = members.listen(&chart, &json!("fdc3.instrument"));
    let expected = [
        ("b1", "privateChannelOnAddContextListenerEvent"),
        ("c1", "addContextListenerResponse"),
    ];
    assert_eq!(kinds(&added), expected);
    let id = members.id.clone();
    let payload = json!({ "privateChannelId": id, "contextType": "fdc3.instrument" });
    assert_eq!(added[0].1["payload"], payload);
    let all = members.listen(&chart, &Value::Null);
    let any = json!({ "privateChannelId": id, "contextType": null });
    assert_eq!(all[0].1["payload"], any);

    let uuid = json!({ "listenerUUID": added[1].1["payload"]["listenerUUID"] });
    let removed = members
        .desk
        .post(&chart, "contextListenerUnsubscribeRequest", &uuid);
    let expected = [
        ("b1", "privateChannelOnUnsubscribeEvent"),
        ("c1", "contextListenerUnsubscribeResponse"),
    ];
    assert_eq!(kinds(&removed), expected);
    assert_eq!(removed[0].1["payload"], payload);
}

#[test]
fn a_member_that_starts_watching_hears_of_the_listeners_already_there() {
    let (mut members, chart, blotter) = Members::new();
    members.listen(&chart, &json!("fdc3.price"));
    members.listen(&blotter, &Value::Null);
    let unsubscribes = members.watch(&blotter, &json!("unsubscribe"));
    let response = ("b1", "privateChannelAddEventListenerResponse");
    assert_eq!(kinds(&unsubscribes), [response]);
    let adds = members.watch(&blotter, &json!("addContextListener"));
    let replayed = ("b1", "privateChannelOnAddContextListenerEvent");
    assert_eq!(kinds(&adds), [response, replayed]);
    let payload = json!({ "privateChannelId": members.id, "contextType": "fdc3.price" });
    assert_eq!(adds[1].1["payload"], payload);
    let every = members.watch(&blotter, &Value::Null);
    assert_eq!(kinds(&every), [response, replayed]);
}

#[test]
fn members_hear_only_the_events_they_watch() {
    let (mut members, chart, blotter) = Members::new();
    members.watch(&blotter, &json!("disconnect"));
    assert_eq!(members.listen(&chart, &Value::Null).len(), 1);
    let left = members.leave(&chart);
    let expected = [
        ("b1", "privateChannelOnDisconnectEvent"),
        ("c1", "privateChannelDisconnectResponse"),
    ];
    assert_eq!(kinds(&left), expected);
    assert_eq!(
        left[0].1["payload"],
        json!({ "privateChannelId": members.id })
    );
}

#[test]
fn a_member_that_leaves_drops_its_listeners_and_the_last_takes_the_channel() {
    let (mut members, chart, blotter) = Members::new();
    members.watch(&chart, &Value::Null);
    members.watch(&blotter, &Value::Null);
    members.listen(&chart, &json!("fdc3.instrument"));
    members.listen(&chart, &Value::Null);
    let expected = [
        ("b1", "privateChannelOnUnsubscribeEvent"),
        ("b1", "privateChannelOnUnsubscribeEvent"),
        ("b1", "privateChannelOnDisconnectEvent"),
        ("c1", "privateChannelDisconnectResponse"),
    ];
    assert_eq!(kinds(&members.leave(&chart)), expected);
    assert_eq!(members.error(&chart), "AccessDenied");
    assert_eq!(members.error(&blotter), Value::Null);
    // The chart dropped its event listener with the channel, so it does not hear the blotter
    // leave.
    let left = members.leave(&blotter);
    assert_eq!(kinds(&left), [("b1", "privateChannelDisconnectResponse")]);
    assert_eq!(members.error(&blotter), "NoChannelFound");
}

#[test]
fn closing_or_reloading_an_instance_leaves_its_private_channels() {
    for reload in [false, true] {
        let (mut members, chart, blotter) = Members::new();
        members.watch(&blotter, &Value::Null);
        members.listen(&chart, &Value::Null);
        let sent = if reload {
            let app = AppId::parse("chart").unwrap();
            members.desk.start(&Launch {
                instance: chart,
                app,
            })
        } else {
            members.desk.close(&chart)
        };
        let expected = [
            ("b1", "privateChannelOnUnsubscribeEvent"),
            ("b1", "privateChannelOnDisconnectEvent"),
        ];
        assert_eq!(kinds(&sent), expected);
        assert_eq!(
            members.error(&blotter),
            Value::Null,
            "the blotter is still in it"
        );
    }
}
